//! Opening a link to a relay over QUIC: the handshake on an endpoint the
//! caller chose, which settles the major by the application protocol name
//! (the relay's list decides, [`crate::major::quic_names`]), then the
//! stream the relay opens with its challenge, and the bytes the TLS session
//! exports for the proof ([`crate::proof`]); or, where the two speak no
//! major in common, the relay's majors answer on that stream
//! ([`crate::majors`]). Nothing here waits on a clock or decides what a
//! failure means: each comes back as it happened, for the caller to sort.

use crate::frame::{FromRelay, ToRelay};
use crate::link::{self, Link};
use crate::major::{Major, NO_MAJOR_IN_COMMON};
use crate::majors::{Majors, NotMajors};
use crate::proof::{EXPORT_LABEL, EXPORTED, Exported};
use std::net::SocketAddr;
use std::sync::Arc;

/// Why a QUIC handshake with a relay gave no connection.
pub enum Connecting {
    /// This machine couldn't set QUIC up, in words.
    Setup(String),
    /// The connection couldn't be started.
    Start(quinn::ConnectError),
    /// The connection started and then failed.
    Connection(quinn::ConnectionError),
}

/// Why a connection to a relay gave no link.
pub enum Accepting {
    /// The connection failed before the relay opened its stream.
    Connection(quinn::ConnectionError),
    /// The TLS session exported nothing.
    Export,
    /// The two speak no major in common: what the relay said it speaks.
    NoMajorInCommon(Majors),
    /// The two speak no major in common, and what the relay said of its
    /// majors can't be read.
    NotMajors(NotMajors),
    /// The handshake settled no name this machine offered: no relay of
    /// this protocol.
    Unsettled,
}

/// What a QUIC connection between a machine and a relay settled.
pub enum Settled {
    /// The major both speak.
    Major(Major),
    /// None in common: the relay says which it speaks ([`Majors`]).
    NoMajorInCommon,
}

/// A QUIC handshake on `endpoint` with the relay `host` at `relay`, under
/// `tls`.
pub async fn connect(
    endpoint: &quinn::Endpoint,
    relay: SocketAddr,
    host: &str,
    tls: rustls::ClientConfig,
) -> Result<quinn::Connection, Connecting> {
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls)
        .map_err(|e| Connecting::Setup(format!("setting up QUIC's TLS: {e}")))?;
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    let transport =
        crate::transport::transport(false).map_err(|e| Connecting::Setup(format!("setting up QUIC: {e:#}")))?;
    config.transport_config(Arc::new(transport));
    let connecting = endpoint.connect_with(config, relay, host).map_err(Connecting::Start)?;
    connecting.await.map_err(Connecting::Connection)
}

/// The stream the relay opens on `connection`, as a link in the major the
/// handshake settled, and what the TLS session exports for the proof.
/// Where it settled no major in common, the relay's majors answer, read
/// from that stream, and the connection is closed.
pub async fn accept(connection: &quinn::Connection) -> Result<(Link<ToRelay, FromRelay>, Exported), Accepting> {
    let settled = settled(connection).ok_or(Accepting::Unsettled)?;
    let (send, mut receive) = connection.accept_bi().await.map_err(Accepting::Connection)?;
    let major = match settled {
        Settled::Major(major) => major,
        Settled::NoMajorInCommon => {
            let read = Majors::read(&mut receive).await;
            connection.close(quinn::VarInt::from_u32(0), b"");
            return Err(read.map_or_else(Accepting::NotMajors, Accepting::NoMajorInCommon));
        }
    };
    let mut exported = [0u8; EXPORTED];
    if connection.export_keying_material(&mut exported, EXPORT_LABEL, b"").is_err() {
        return Err(Accepting::Export);
    }
    Ok((link::over(receive, send, Some(connection.clone()), major), Exported::new(exported)))
}

/// What `connection`'s handshake settled, by its application protocol
/// name; `None` for no name this release speaks.
pub fn settled(connection: &quinn::Connection) -> Option<Settled> {
    let data = connection.handshake_data()?.downcast::<quinn::crypto::rustls::HandshakeData>().ok()?;
    let name = data.protocol?;
    if name == NO_MAJOR_IN_COMMON {
        return Some(Settled::NoMajorInCommon);
    }
    Major::named(&name).map(Settled::Major)
}
