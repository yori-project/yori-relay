//! Taking connections: over QUIC here, and over
//! TLS on TCP ([`tcp`]), each counted against its ranges' limits and the
//! relay's as it arrives (only once its address answered from there),
//! then served the same way ([`super::serve`]), in the major its handshake
//! settled. One that settled none in common is told which the relay speaks
//! ([`majors`]), counted as any other until it ends.

mod majors;
mod tcp;
mod telling;

pub(super) use tcp::tcp;

use super::identity::Shown;
use super::serve::{Handshaken, serve};
use super::{Shared, canonical};
use anyhow::{Context as _, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use yori_relay_protocol::handshake::quic::{Settled, settled};
use yori_relay_protocol::link;
use yori_relay_protocol::proof::Exported;
use yori_relay_protocol::proof::{EXPORT_LABEL, EXPORTED};

/// How many ports are tried for one that is free for UDP and TCP alike.
const PORTS_TRIED: usize = 16;

/// Listen on `udp` and on `tcp`. A relay serves both on one port number, so a
/// `tcp` with port 0 means the port `udp` got: when the OS picked that one and
/// TCP can't have it, another is picked.
pub(super) async fn listen(udp: SocketAddr, tcp: SocketAddr) -> Result<(std::net::UdpSocket, TcpListener)> {
    let mut tried = 0;
    loop {
        tried += 1;
        let socket = crate::server::socket::udp(udp).with_context(|| format!("listening on UDP {udp}"))?;
        let port = if tcp.port() == 0 { socket.local_addr()?.port() } else { tcp.port() };
        let tcp = SocketAddr::new(tcp.ip(), port);
        match TcpListener::bind(tcp).await {
            Ok(listener) => return Ok((socket, listener)),
            Err(e) if udp.port() == 0 && e.kind() == std::io::ErrorKind::AddrInUse && tried < PORTS_TRIED => {}
            Err(e) => return Err(e).with_context(|| format!("listening on TCP {tcp}")),
        }
    }
}

/// The relay's QUIC endpoint on `socket`, taking connections with
/// `server` unless one is given its own as it arrives.
pub(super) fn quic_endpoint(socket: std::net::UdpSocket, server: Arc<quinn::ServerConfig>) -> Result<quinn::Endpoint> {
    let runtime = quinn::default_runtime().context("no async runtime")?;
    let server = Arc::unwrap_or_clone(server);
    let mut config = quinn::EndpointConfig::default();
    // A machine's end keeps each connection to its relay to where it was
    // heard by the ids its handshake named: they are never retired.
    config.cid_generator(|| Box::new(yori_relay_protocol::connection_ids::ConnectionIds));
    quinn::Endpoint::new(config, Some(server), socket, runtime).context("starting the QUIC endpoint")
}

/// Take QUIC connections until the endpoint closes. The connections'
/// tasks end with this one.
pub(super) async fn quic(endpoint: quinn::Endpoint, shared: Arc<Shared>) {
    let mut serving = JoinSet::new();
    loop {
        tokio::select! {
            incoming = endpoint.accept() => {
                let Some(incoming) = incoming else { return };
                // An address counts only once it answered from there: a
                // forged one can't use up someone else's limits.
                if !incoming.remote_address_validated() {
                    let _ = incoming.retry();
                    continue;
                }
                let address = canonical(incoming.remote_address());
                // Refused at a limit as QUIC refuses a connection, which a
                // machine tells apart from silence.
                let Ok((arriving, ended)) = shared.arrive(address) else {
                    incoming.refuse();
                    continue;
                };
                let shown = shared.showing.now();
                let handshake = async move { Some((arriving, quic_handshake(incoming, shown).await?)) };
                serving.spawn(serve(shared.clone(), ended, handshake));
            }
            Some(_) = serving.join_next() => {}
        }
    }
}

/// Finish a QUIC handshake with what is `shown`, and open the
/// connection's one stream, in the major the handshake settled.
async fn quic_handshake(incoming: quinn::Incoming, shown: Arc<Shown>) -> Option<Handshaken> {
    let connection = incoming.accept_with(shown.quic.clone()).ok()?.await.ok()?;
    let major = match settled(&connection)? {
        Settled::Major(major) => major,
        Settled::NoMajorInCommon => {
            majors::tell(&connection).await;
            return None;
        }
    };
    let (send, receive) = connection.open_bi().await.ok()?;
    let mut exported = [0u8; EXPORTED];
    connection.export_keying_material(&mut exported, EXPORT_LABEL, b"").ok()?;
    let link = link::over(receive, send, Some(connection), major);
    Some(Handshaken { link, exported: Exported::new(exported), shown })
}
