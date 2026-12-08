//! The relay protocol's frames (protocol.md): what a
//! machine and a relay say to each other, the same over QUIC and over TLS on
//! TCP. Control frames go on the connection's one stream, each a length and a
//! postcard message (D5); a relayed packet goes in a QUIC datagram where there
//! is one ([`datagram`]), and in a [`Wire::Packet`] frame on the stream where
//! there isn't.

use crate::proof::KnownAs;
use crate::take_over;
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::time::Duration;

mod kinds;
mod refusal;

pub use kinds::Kinds;
pub(crate) use kinds::unknown_kind;
pub use refusal::{DialRefused, ListenRefused, Refused};

/// The ALPN of a connection to a relay over QUIC. TLS over TCP speaks
/// HTTP's instead ([`crate::upgrade`]).
pub const ALPN: &[u8] = b"yori-relay";

/// What `Prove` and `Challenge` say in their `version`, frozen at 2: the
/// relays of 0.4.38 refuse a proof that says another. Nothing else reads
/// it. The frames change by shape, never by a version: a new ability is
/// a new kind after the last ([`Kinds`]), and the kinds released never
/// change (protocol.md).
pub const VERSION: u16 = 2;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DialId(pub u32);

/// What a machine says to a relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToRelay {
    /// The answer to [`FromRelay::Challenge`]: this connection is `key`'s.
    /// `signature` is that key's over the challenge, `relay` and the
    /// session ([`crate::proof`]). Until a relay has taken it, it takes
    /// nothing else. With `takes_over`, it takes the place of the
    /// connection of that key whose secret this proves, made on this
    /// connection ([`crate::take_over`]).
    Prove { version: u16, key: [u8; 32], relay: KnownAs, signature: Vec<u8>, takes_over: Option<take_over::Claim> },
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromRelay {
    /// A connection's first frame: sign this to prove a key. It stays the
    /// first variant, of this shape, always; its `version` is always
    /// [`VERSION`], and a machine goes on whatever it says.
    Challenge {
        version: u16,
        nonce: [u8; 32],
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
    /// doesn't know: its `kind`. The connection goes on.
    NotUnderstood {
        kind: u32,
    },
}

/// The most dials one [`FromRelay::Place`] names: what fits a frame.
pub const PLACE_DIALS: usize = 32;

/// The most dials a place may have, those it asked for and those made to
/// it together: a relay makes none past it, so what it says of a place
/// taken over is bounded, and a machine told of more ends the connection.
pub const MAX_PLACE_DIALS: usize = 1024;

/// One of a place's dials, as [`FromRelay::Place`] says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaceDial {
    /// One the place asked for with `ask`, open once its listener
    /// accepted it.
    Asked { ask: u32, dial: DialId, open: bool },
    /// One made to the place from `address`, open once it accepted it.
    Arrived { dial: DialId, address: SocketAddr, open: bool },
}

/// A frame on the stream: a control frame, or a packet where no datagram
/// carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn round_trip<F: Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(frame: F) {
        let bytes = postcard::to_stdvec(&frame).unwrap();
        assert!(bytes.len() <= MAX_FRAME, "{frame:?} is {} bytes", bytes.len());
        assert_eq!(postcard::from_bytes::<F>(&bytes).unwrap(), frame);
    }

    /// A proof at its biggest but for the relay it names and the place it
    /// takes over.
    fn prove(relay: KnownAs, takes_over: Option<take_over::Claim>) -> ToRelay {
        ToRelay::Prove { version: VERSION, key: [7; 32], relay, signature: vec![9; 64], takes_over }
    }

    /// Frames as release 0.4.38 wrote them: a relay and a machine of
    /// different releases read each other's bytes, so these
    /// never change.
    #[test]
    fn frames_are_the_bytes_releases_before_wrote() {
        let hex = |frame: &[u8]| frame.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let named = KnownAs::Name("relay.example.org".into());
        let frames: [(Vec<u8>, &str); 4] = [
            (
                postcard::to_stdvec(&Wire::Control(prove(named, None))).unwrap(),
                "0000020707070707070707070707070707070707070707070707070707070707070707001172656c61792e6578616d706c652e6f7267400909090909090909090909090909090909090909090909090909090909090909090909090909090909090909090909090909090909090909090909090909090900",
            ),
            (
                postcard::to_stdvec(&Wire::Control(ToRelay::Dial { ask: 3, to: [1; 32] })).unwrap(),
                "0002030101010101010101010101010101010101010101010101010101010101010101",
            ),
            (
                postcard::to_stdvec(&Wire::Control(FromRelay::Challenge { version: VERSION, nonce: [1; 32] })).unwrap(),
                "0000020101010101010101010101010101010101010101010101010101010101010101",
            ),
            (
                postcard::to_stdvec(&Wire::<ToRelay>::Packet { dial: DialId(3), packet: Bytes::from_static(b"hi") })
                    .unwrap(),
                "0103026869",
            ),
        ];
        let (written, said): (Vec<String>, Vec<&str>) = frames.iter().map(|(bytes, said)| (hex(bytes), *said)).unzip();
        assert_eq!(written, said);
    }

    #[test]
    fn every_frame_round_trips_within_a_frame() {
        let address: SocketAddr = "[2001:db8::7]:4710".parse().unwrap();
        let secret = take_over::Secret::new().unwrap();
        let claim = secret.claim(u32::MAX, &crate::proof::Exported::new([5; crate::proof::EXPORTED]));
        for frame in [
            prove(KnownAs::Pin([5; 32]), None),
            prove(KnownAs::Name("a".repeat(253)), Some(claim)),
            ToRelay::Listen,
            ToRelay::Dial { ask: u32::MAX, to: [3; 32] },
            ToRelay::Cancel { ask: u32::MAX },
            ToRelay::Accept { dial: DialId(u32::MAX) },
            ToRelay::HangUp { dial: DialId(4) },
            ToRelay::Ping,
            ToRelay::HoldsSecret,
            ToRelay::Leaving,
        ] {
            round_trip(Wire::Control(frame));
        }
        for frame in [
            FromRelay::Challenge { version: VERSION, nonce: [1; 32] },
            FromRelay::Proved { address, secret, keeps_place: u16::MAX },
            FromRelay::Refused(Refused::Version { relay: VERSION }),
            FromRelay::Refused(Refused::NotProved),
            FromRelay::Refused(Refused::TooManyConnections),
            FromRelay::Refused(Refused::TooManyFromAddress),
            FromRelay::Refused(Refused::NotTakenOver),
            FromRelay::Listening,
            FromRelay::NotListening(ListenRefused::AlreadyListening),
            FromRelay::Dialed { ask: 1, dial: DialId(2) },
            FromRelay::NotDialed { ask: 1, why: DialRefused::NobodyListening },
            FromRelay::NotDialed { ask: 1, why: DialRefused::AlreadyDialed },
            FromRelay::NotDialed { ask: 1, why: DialRefused::TooManyMachines },
            FromRelay::NotDialed { ask: 1, why: DialRefused::TooManyDials },
            FromRelay::NotDialed { ask: 1, why: DialRefused::ListenerBusy },
            FromRelay::NotDialed { ask: 1, why: DialRefused::NoAnswer },
            FromRelay::Arrived { dial: DialId(5), address },
            FromRelay::Ended { dial: DialId(5) },
            FromRelay::Limiting,
            FromRelay::Pong { address },
            FromRelay::NotUnderstood { kind: u32::MAX },
        ] {
            round_trip(Wire::Control(frame));
        }
        // A place's dials at their biggest, as many as one frame names.
        let (ask, dial) = (u32::MAX, DialId(u32::MAX));
        let asked = [PlaceDial::Asked { ask, dial, open: true }; PLACE_DIALS];
        let arrived = [PlaceDial::Arrived { dial, address, open: false }; PLACE_DIALS];
        for dials in [asked, arrived] {
            round_trip(Wire::Control(FromRelay::Place { listening: true, dials: dials.to_vec(), more: true }));
        }
        round_trip(Wire::<ToRelay>::Packet { dial: DialId(u32::MAX), packet: Bytes::from(vec![0xa5; MAX_PACKET]) });
    }

    #[test]
    fn each_frame_keeps_its_number_on_the_wire() {
        // postcard writes a variant as its number, in the order declared:
        // a frame that moved would read as another to the other end.
        let number = |bytes: Vec<u8>| bytes[0];
        let to_relay = |frame: ToRelay| number(postcard::to_stdvec(&frame).unwrap());
        assert_eq!((to_relay(ToRelay::Ping), to_relay(ToRelay::HoldsSecret), to_relay(ToRelay::Leaving)), (6, 7, 8));
        let challenge = FromRelay::Challenge { version: VERSION, nonce: [1; 32] };
        assert_eq!(number(postcard::to_stdvec(&challenge).unwrap()), 0, "the challenge stays first");
        let refused = |why: Refused| number(postcard::to_stdvec(&why).unwrap());
        let numbers =
            [Refused::NotProved, Refused::TooManyConnections, Refused::TooManyFromAddress, Refused::NotTakenOver];
        assert_eq!(numbers.map(refused), [1, 2, 3, 4]);
        assert_eq!(refused(Refused::Version { relay: VERSION }), 0);
    }

    #[test]
    fn a_machine_takes_a_relay_to_keep_its_place_for_what_it_says_within_bounds() {
        assert_eq!(kept_for(90), Duration::from_secs(90));
        assert_eq!(kept_for(30), KEEPS_PLACE_LEAST);
        assert_eq!(kept_for(600), KEEPS_PLACE_MOST);
        assert_eq!(kept_for(0), KEEPS_PLACE_LEAST, "a relay can't make it give its place up at once");
        assert_eq!(kept_for(u16::MAX), KEEPS_PLACE_MOST, "a relay can't make it wait for ever");
    }

    #[test]
    fn a_datagram_is_the_dial_then_the_packet() {
        let sent = datagram(DialId(0x0102_0304), b"quic");
        assert_eq!(&sent[..], b"\x01\x02\x03\x04quic");
        assert_eq!(from_datagram(&sent), Some((DialId(0x0102_0304), Bytes::from_static(b"quic"))));
        // No packet, no dial, or more than a packet.
        assert_eq!(from_datagram(&Bytes::from_static(b"\x01\x02\x03\x04")), None);
        assert_eq!(from_datagram(&Bytes::from_static(b"\x01\x02")), None);
        assert_eq!(from_datagram(&datagram(DialId(1), &[0; MAX_PACKET + 1])), None);
        assert!(from_datagram(&datagram(DialId(1), &[0; MAX_PACKET])).is_some());
    }

    proptest! {
        /// Whatever arrives, reading it as a frame or a datagram never
        /// panics, and what reads as one writes back as the same thing.
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..MAX_FRAME + 8)) {
            if let Ok(frame) = postcard::from_bytes::<Wire<ToRelay>>(&bytes) {
                let again = postcard::to_stdvec(&frame).unwrap();
                prop_assert_eq!(postcard::from_bytes::<Wire<ToRelay>>(&again).unwrap(), frame);
            }
            if let Ok(frame) = postcard::from_bytes::<Wire<FromRelay>>(&bytes) {
                let again = postcard::to_stdvec(&frame).unwrap();
                prop_assert_eq!(postcard::from_bytes::<Wire<FromRelay>>(&again).unwrap(), frame);
            }
            let bytes = Bytes::from(bytes);
            if let Some((dial, packet)) = from_datagram(&bytes) {
                prop_assert_eq!(datagram(dial, &packet), bytes);
            }
        }
    }
}
