//! Opening a link to a relay over QUIC: the handshake on an endpoint the
//! caller chose, then the stream the relay opens with its challenge, and
//! the bytes the TLS session exports for the proof ([`crate::proof`]).
//! Nothing here waits on a clock or decides what a failure means: each
//! comes back as it happened, for the caller to sort.

use crate::frame::{FromRelay, ToRelay};
use crate::link::{self, Link};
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

/// The stream the relay opens on `connection`, as a link, and what the TLS
/// session exports for the proof.
pub async fn accept(connection: &quinn::Connection) -> Result<(Link<ToRelay, FromRelay>, Exported), Accepting> {
    let (send, receive) = connection.accept_bi().await.map_err(Accepting::Connection)?;
    let mut exported = [0u8; EXPORTED];
    if connection.export_keying_material(&mut exported, EXPORT_LABEL, b"").is_err() {
        return Err(Accepting::Export);
    }
    Ok((link::over(receive, send, Some(connection.clone())), Exported::new(exported)))
}
