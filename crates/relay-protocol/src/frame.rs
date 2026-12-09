//! The relay protocol's frames (protocol.md): what a
//! machine and a relay say to each other, the same over QUIC and over TLS on
//! TCP, as this crate's own types. Each major encodes them in its own way
//! ([`Coded`]): legacy as 0.1.0 does (the crate's `legacy`, frozen), major
//! 1 in Protocol Buffers (its `major_one`). Control frames go on the
//! connection's one stream, each after its length; a relayed packet goes in
//! a QUIC datagram where there is one ([`datagram`]), the same in every
//! major, and in a [`Wire::Packet`] frame on the stream where there isn't.

use crate::capabilities::Capabilities;
use crate::proof::KnownAs;
use crate::take_over;
use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;

mod coded;
mod refusal;

pub use coded::{Coded, Decoded, place_said};
pub use refusal::{DialRefused, ListenRefused, Refused};

/// The most bytes of one relayed packet: the size every QUIC path
/// carries. A connection between two machines never sends a bigger one
/// while a relay may carry it (`yori-net` sets it up so), and a relay
/// passes none.
pub const MAX_PACKET: usize = 1200;

/// The most bytes of a frame on the stream: a packet, and room for what
/// names it.
pub const MAX_FRAME: usize = MAX_PACKET + 64;

/// How often a machine sends [`ToRelay::Ping`], so each end knows the
/// other is there and its public address stays current.
pub const PING_EVERY: Duration = Duration::from_secs(10);

/// How long either end hears nothing before it gives the connection up.
pub const SILENT_FOR: Duration = Duration::from_secs(30);

/// The least a machine takes a relay to keep its place for once its
/// holder went quiet ([`FromRelay::Proved`]'s `keeps_place`), whatever
/// the relay says: a relay can't make a machine give its place up at
/// once.
pub const KEEPS_PLACE_LEAST: Duration = Duration::from_secs(30);

/// The most a machine takes a relay to keep its place for, whatever the
/// relay says: a relay can't make a machine wait on a place for ever.
pub const KEEPS_PLACE_MOST: Duration = Duration::from_secs(600);

/// How long a machine takes a relay that said `keeps_place` to keep its
/// place once its holder went quiet: that many seconds, within
/// [`KEEPS_PLACE_LEAST`] and [`KEEPS_PLACE_MOST`].
pub fn kept_for(keeps_place: u16) -> Duration {
    Duration::from_secs(u64::from(keeps_place)).clamp(KEEPS_PLACE_LEAST, KEEPS_PLACE_MOST)
}

/// One dial on one connection to a relay: what a packet says it belongs
/// to. The relay gives each end of a dial a number of that end's own, so a
/// number means nothing on any other connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DialId(pub u32);

/// What a machine says to a relay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToRelay {
    /// The answer to [`FromRelay::Challenge`]: this connection is `key`'s.
    /// `signature` is that key's over the challenge, `relay` and the
    /// session ([`crate::proof`]). Until a relay has taken it, it takes
    /// nothing else. With `takes_over`, it takes the place of the
    /// connection of that key whose secret this proves, made on this
    /// connection ([`crate::take_over`]). `capabilities` are what the
    /// machine can do, in major 1; legacy carries none.
    Prove {
        key: [u8; 32],
        relay: KnownAs,
        signature: Vec<u8>,
        takes_over: Option<take_over::Claim>,
        capabilities: Capabilities,
    },
    /// Receive the dials made to this connection's key.
    Listen,
    /// Reach whoever listens for the key `to`. `ask` comes back with the
    /// answer.
    Dial { ask: u32, to: [u8; 32] },
    /// Never mind the dial asked for with `ask`, if it isn't open yet.
    /// (One that is open is ended with [`ToRelay::HangUp`].)
    Cancel { ask: u32 },
    /// A listener's word that it has heard of the dial
    /// [`FromRelay::Arrived`] told it of: packets may now come.
    Accept { dial: DialId },
    /// This end is done with a dial.
    HangUp { dial: DialId },
    /// Answered with [`FromRelay::Pong`].
    Ping,
    /// A connection that took a place over has heard its
    /// [`FromRelay::Proved`]: it holds the secret it was given there, and
    /// the place's secret before it takes the place over no more.
    HoldsSecret,
    /// This machine is done with the place this connection holds: the
    /// relay ends its listening and its dials (their other ends told
    /// [`FromRelay::Ended`]), forgets it at once rather than keep it for a
    /// take-over, and hangs up. From a connection whose place another
    /// holds it is as anything else such a connection says: it is hung
    /// up on, and the place is untouched.
    Leaving,
}

/// What a relay says to a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromRelay {
    /// A connection's first frame: sign this to prove a key.
    /// `capabilities` are what the relay can do, in major 1; legacy carries
    /// none.
    Challenge {
        nonce: [u8; 32],
        capabilities: Capabilities,
    },
    /// The key is proved, and any connection it took over is this one
    /// now. `address` is where the relay sees this machine; `secret` is
    /// this connection's, for a later one to take it over by;
    /// `keeps_place` is how many seconds after it last heard the holder
    /// of a place that went quiet the relay keeps it for a take-over,
    /// which a machine takes as [`kept_for`] says.
    Proved {
        address: SocketAddr,
        secret: take_over::Secret,
        keeps_place: u16,
    },
    /// The proof wasn't taken; the relay then ends the connection.
    Refused(Refused),
    /// This connection now listens for its key.
    Listening,
    NotListening(ListenRefused),
    /// The dial asked for with `ask` is open: packets pass, named `dial`.
    Dialed {
        ask: u32,
        dial: DialId,
    },
    NotDialed {
        ask: u32,
        why: DialRefused,
    },
    /// To a listener: someone dialed its key, from `address` as the relay
    /// saw it. Answered with [`ToRelay::Accept`].
    Arrived {
        dial: DialId,
        address: SocketAddr,
    },
    /// The other end of a dial is done with it, or gone.
    Ended {
        dial: DialId,
    },
    /// This key is past the relay's limits: its packets are held back.
    Limiting,
    /// `address` is where the relay sees this machine now.
    Pong {
        address: SocketAddr,
    },
    /// What a place taken over has, said right after its `Proved`: whether it
    /// listens, and its dials as they are, in as many of these as they take (at
    /// most [`PLACE_DIALS`] each), the last with `more: false`. What the
    /// machine's end knew of the place and isn't here is gone; what the
    /// connection it had never heard is here.
    Place {
        listening: bool,
        dials: Vec<PlaceDial>,
        more: bool,
    },
    /// To a proved machine that sent a control frame of a kind this relay
    /// doesn't know: its `kind`, its number in the connection's major (in
    /// legacy its place among the kinds, in major 1 its field's number).
    /// The connection goes on.
    NotUnderstood {
        kind: u32,
    },
}

/// The most dials one [`FromRelay::Place`] names in legacy: what fits a
/// frame there. Major 1 fits as many as its frame holds ([`place_said`]).
pub const PLACE_DIALS: usize = 32;

/// The most dials a place may have, those it asked for and those made to
/// it together: a relay makes none past it, so what it says of a place
/// taken over is bounded, and a machine told of more ends the connection.
pub const MAX_PLACE_DIALS: usize = 1024;

/// One of a place's dials, as [`FromRelay::Place`] says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceDial {
    /// One the place asked for with `ask`, open once its listener
    /// accepted it.
    Asked { ask: u32, dial: DialId, open: bool },
    /// One made to the place from `address`, open once it accepted it.
    Arrived { dial: DialId, address: SocketAddr, open: bool },
}

/// A frame on the stream: a control frame, or a packet where no datagram
/// carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wire<F> {
    Control(F),
    Packet { dial: DialId, packet: Bytes },
}

/// The bytes of [`DialId`] before the packet in a datagram.
const DIAL: usize = 4;

/// `packet` on `dial` as a QUIC datagram: the dial (4 bytes, big-endian),
/// then the packet as it is.
pub fn datagram(dial: DialId, packet: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(DIAL + packet.len());
    out.extend_from_slice(&dial.0.to_be_bytes());
    out.extend_from_slice(packet);
    Bytes::from(out)
}

/// The dial and packet in a datagram; `None` for one with no packet, or
/// one past [`MAX_PACKET`].
pub fn from_datagram(datagram: &Bytes) -> Option<(DialId, Bytes)> {
    let dial = datagram.first_chunk::<DIAL>()?;
    let packet = datagram.slice(DIAL..);
    let fits = !packet.is_empty() && packet.len() <= MAX_PACKET;
    fits.then(|| (DialId(u32::from_be_bytes(*dial)), packet))
}

#[cfg(test)]
mod tests;
