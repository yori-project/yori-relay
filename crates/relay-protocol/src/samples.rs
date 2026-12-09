//! Tests only: a frame of every kind, every variant of what it holds
//! included, with numbers near each type's most, addresses of both kinds
//! and lists of two: what the golden bytes of each major are written from,
//! and what each major is held to read back.

use crate::capabilities::Capabilities;
use crate::frame::{DialId, DialRefused, FromRelay, ListenRefused, MAX_PACKET, PlaceDial, Refused, ToRelay};
use crate::proof::{Exported, KnownAs};
use crate::take_over::{Claim, Secret};
use std::net::SocketAddr;

pub(crate) fn v4() -> SocketAddr {
    "203.0.113.254:65535".parse().unwrap()
}

pub(crate) fn v6() -> SocketAddr {
    "[2001:db8:ffff:ffff:ffff:ffff:ffff:fffe]:65534".parse().unwrap()
}

fn claim() -> Claim {
    Secret([0xa5; 32]).claim(u32::MAX, &Exported::new([0x5a; 32]))
}

/// A machine's frames, its proofs listing `capabilities`.
pub(crate) fn to_relay(capabilities: &Capabilities) -> Vec<(&'static str, ToRelay)> {
    let prove = |relay, takes_over| ToRelay::Prove {
        key: [0xfe; 32],
        relay,
        signature: (0..64).collect(),
        takes_over,
        capabilities: capabilities.clone(),
    };
    vec![
        ("Prove-Name", prove(KnownAs::Name("relay.example.org".into()), None)),
        ("Prove-Pin-TakesOver", prove(KnownAs::Pin([0xfd; 32]), Some(claim()))),
        ("Listen", ToRelay::Listen),
        ("Dial", ToRelay::Dial { ask: u32::MAX, to: [0xfc; 32] }),
        ("Cancel", ToRelay::Cancel { ask: u32::MAX - 1 }),
        ("Accept", ToRelay::Accept { dial: DialId(u32::MAX) }),
        ("HangUp", ToRelay::HangUp { dial: DialId(u32::MAX - 1) }),
        ("Ping", ToRelay::Ping),
        ("HoldsSecret", ToRelay::HoldsSecret),
        ("Leaving", ToRelay::Leaving),
    ]
}

/// A relay's frames, its challenge listing `capabilities`: those of a
/// relay's connection first, then those of listening and dials.
pub(crate) fn from_relay(capabilities: &Capabilities) -> Vec<(&'static str, FromRelay)> {
    let secret = || Secret([0xa5; 32]);
    let mut frames = vec![
        ("Challenge", FromRelay::Challenge { nonce: [0xfb; 32], capabilities: capabilities.clone() }),
        ("Proved-V4", FromRelay::Proved { address: v4(), secret: secret(), keeps_place: u16::MAX }),
        ("Proved-V6", FromRelay::Proved { address: v6(), secret: secret(), keeps_place: u16::MAX - 1 }),
        ("Refused-NotProved", FromRelay::Refused(Refused::NotProved)),
        ("Refused-TooManyConnections", FromRelay::Refused(Refused::TooManyConnections)),
        ("Refused-TooManyFromAddress", FromRelay::Refused(Refused::TooManyFromAddress)),
        ("Refused-NotTakenOver", FromRelay::Refused(Refused::NotTakenOver)),
        ("Limiting", FromRelay::Limiting),
        ("Pong-V4", FromRelay::Pong { address: v4() }),
        ("Pong-V6", FromRelay::Pong { address: v6() }),
        ("NotUnderstood", FromRelay::NotUnderstood { kind: u32::MAX }),
    ];
    frames.extend(of_listening_and_dials());
    frames
}

fn of_listening_and_dials() -> Vec<(&'static str, FromRelay)> {
    let asked = PlaceDial::Asked { ask: u32::MAX, dial: DialId(u32::MAX - 1), open: true };
    let arrived = |address| PlaceDial::Arrived { dial: DialId(u32::MAX), address, open: false };
    let not_dialed = |why| FromRelay::NotDialed { ask: u32::MAX, why };
    vec![
        ("Listening", FromRelay::Listening),
        ("NotListening-AlreadyListening", FromRelay::NotListening(ListenRefused::AlreadyListening)),
        ("Dialed", FromRelay::Dialed { ask: u32::MAX, dial: DialId(u32::MAX - 1) }),
        ("NotDialed-NobodyListening", not_dialed(DialRefused::NobodyListening)),
        ("NotDialed-AlreadyDialed", not_dialed(DialRefused::AlreadyDialed)),
        ("NotDialed-TooManyMachines", not_dialed(DialRefused::TooManyMachines)),
        ("NotDialed-TooManyDials", not_dialed(DialRefused::TooManyDials)),
        ("NotDialed-ListenerBusy", not_dialed(DialRefused::ListenerBusy)),
        ("NotDialed-NoAnswer", not_dialed(DialRefused::NoAnswer)),
        ("Arrived-V4", FromRelay::Arrived { dial: DialId(u32::MAX), address: v4() }),
        ("Arrived-V6", FromRelay::Arrived { dial: DialId(u32::MAX - 1), address: v6() }),
        ("Ended", FromRelay::Ended { dial: DialId(u32::MAX) }),
        ("Place-Asked-Arrived-V6", FromRelay::Place { listening: true, dials: vec![asked, arrived(v6())], more: true }),
        (
            "Place-Arrived-V4-Asked",
            FromRelay::Place { listening: false, dials: vec![arrived(v4()), asked], more: false },
        ),
    ]
}

/// A relayed packet at its biggest.
pub(crate) fn packet() -> Vec<u8> {
    (0..MAX_PACKET).map(|i| (i % 251) as u8).collect()
}

/// The dial of the packet a machine sends, and of the one a relay sends.
pub(crate) const MACHINE_PACKET: DialId = DialId(u32::MAX);
pub(crate) const RELAY_PACKET: DialId = DialId(u32::MAX - 1);
