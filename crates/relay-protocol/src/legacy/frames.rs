//! The frames of release 0.1.0, frozen: each type as that release declared
//! it, for postcard, which writes a value by its shape alone (a variant as
//! its place in the order declared, a number as a varint, a newtype as what
//! it wraps). Nothing here ever changes: the golden bytes in
//! `golden/0.1.0/` hold every frame to what 0.1.0 wrote.

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

/// One dial on one connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DialId(pub u32);

/// What a machine says to a relay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ToRelay {
    Prove { version: u16, key: [u8; 32], relay: KnownAs, signature: Vec<u8>, takes_over: Option<Claim> },
    Listen,
    Dial { ask: u32, to: [u8; 32] },
    Cancel { ask: u32 },
    Accept { dial: DialId },
    HangUp { dial: DialId },
    Ping,
    HoldsSecret,
    Leaving,
}

/// What a relay says to a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum FromRelay {
    Challenge { version: u16, nonce: [u8; 32] },
    Proved { address: SocketAddr, secret: Secret, keeps_place: u16 },
    Refused(Refused),
    Listening,
    NotListening(ListenRefused),
    Dialed { ask: u32, dial: DialId },
    NotDialed { ask: u32, why: DialRefused },
    Arrived { dial: DialId, address: SocketAddr },
    Ended { dial: DialId },
    Limiting,
    Pong { address: SocketAddr },
    Place { listening: bool, dials: Vec<PlaceDial>, more: bool },
    NotUnderstood { kind: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Refused {
    Version { relay: u16 },
    NotProved,
    TooManyConnections,
    TooManyFromAddress,
    NotTakenOver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ListenRefused {
    AlreadyListening,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum DialRefused {
    NobodyListening,
    AlreadyDialed,
    TooManyMachines,
    TooManyDials,
    ListenerBusy,
    NoAnswer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum PlaceDial {
    Asked { ask: u32, dial: DialId, open: bool },
    Arrived { dial: DialId, address: SocketAddr, open: bool },
}

/// A frame on the stream.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Wire<F> {
    Control(F),
    Packet { dial: DialId, packet: Bytes },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum KnownAs {
    Name(String),
    Pin([u8; 32]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Claim {
    pub place: Place,
    pub proof: Proof,
    pub number: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Secret(pub [u8; 32]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Place(pub [u8; 32]);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Proof(pub [u8; 32]);
