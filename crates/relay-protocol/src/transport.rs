//! How QUIC is set up between a machine and a relay, the same at both
//! ends: one stream, which the relay opens, and datagrams
//! big enough for a whole relayed packet.

use crate::frame::SILENT_FOR;
use anyhow::{Context as _, Result};
use std::sync::Arc;
use std::time::Duration;

mod congestion;

/// The UDP payload a connection to a relay starts at: what fits the
/// smallest IPv6 path (1280 bytes, less IPv6's and UDP's 48), so the
/// handshake gets through wherever UDP does. A whole relayed packet
/// ([`crate::frame::MAX_PACKET`]: QUIC's own minimum, which the
/// connection inside can't go under) with its dial and QUIC's header and
/// tag around it is a little more than that. QUIC looks for what the
/// path really carries as soon as the connection is up, and until it
/// has found room, and for good on a path that has none, whole packets
/// go on the stream ([`crate::link`]).
const STARTING_MTU: u16 = 1232;

/// The round trip a connection to a relay assumes before it has measured
/// one. QUIC sends a lost handshake packet again after about three times
/// this (quinn's default, 333 ms, waits 1 s), and a machine gives the
/// relay's UDP port 1 s before it goes over TCP for as long as that
/// connection lasts ([`crate::client::UDP_PATIENCE`]): at
/// 100 ms a lost first packet is sent again after 300 ms and again
/// after 900 ms, both within that second, so one loss doesn't cost UDP.
/// A relay further away than this sends a handshake packet twice now and
/// then, a few hundred bytes.
const INITIAL_RTT: Duration = Duration::from_millis(100);

/// The datagrams a connection keeps, each way, before the oldest go:
/// what a relay holds back for a key past its limits is never more.
const DATAGRAMS: usize = 256 << 10;

/// What the stream may hold unread, and the connection in all.
const STREAM_WINDOW: u32 = 256 << 10;

/// The transport of a connection to a relay. The `accepting` end is the
/// relay, which opens the stream; the machine opens none.
pub fn transport(accepting: bool) -> Result<quinn::TransportConfig> {
    let mut transport = quinn::TransportConfig::default();
    let idle = quinn::IdleTimeout::try_from(SILENT_FOR).context("the idle timeout is too long")?;
    transport
        .max_idle_timeout(Some(idle))
        .initial_rtt(INITIAL_RTT)
        .initial_mtu(STARTING_MTU)
        .congestion_controller_factory(Arc::new(congestion::RelayCubicFactory::new()))
        .max_concurrent_bidi_streams(quinn::VarInt::from_u32(u32::from(!accepting)))
        .max_concurrent_uni_streams(quinn::VarInt::from_u32(0))
        .stream_receive_window(quinn::VarInt::from_u32(STREAM_WINDOW))
        .receive_window(quinn::VarInt::from_u32(STREAM_WINDOW))
        .datagram_receive_buffer_size(Some(DATAGRAMS))
        .datagram_send_buffer_size(DATAGRAMS);
    Ok(transport)
}

#[cfg(test)]
mod tests;
