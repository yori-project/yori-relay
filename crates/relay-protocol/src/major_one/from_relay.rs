//! What a relay says, in major 1 and as this crate's own, each way. A
//! reason this release doesn't know, or none, is `Unknown`, and the
//! connection goes on as its refusal says.

use super::m1::{self, from_relay::Kind};
use super::values::{address, bytes32, own_address};
use crate::capabilities::Capabilities;
use crate::frame::{DialId, DialRefused, FromRelay, ListenRefused, PlaceDial, Refused};
use crate::take_over::Secret;

/// The field numbers of `FromRelay`'s kinds this release knows: a field
/// past them is a kind from a newer relay.
pub(super) const KINDS: &[u32] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];

pub(super) fn wire(frame: FromRelay) -> m1::FromRelay {
    let kind = match frame {
        FromRelay::Listening => Kind::Listening(m1::Listening {}),
        FromRelay::NotListening(why) => Kind::NotListening(m1::NotListening { why: listen_refusal(why) as i32 }),
        FromRelay::Dialed { ask, dial } => Kind::Dialed(m1::Dialed { ask, dial: dial.0 }),
        FromRelay::NotDialed { ask, why } => Kind::NotDialed(m1::NotDialed { ask, why: dial_refusal(why) as i32 }),
        FromRelay::Arrived { dial, address: at } => {
            Kind::Arrived(m1::Arrived { dial: dial.0, address: Some(address(at)) })
        }
        FromRelay::Ended { dial } => Kind::Ended(m1::Ended { dial: dial.0 }),
        FromRelay::Place { listening, dials, more } => {
            Kind::Place(m1::Place { listening, dials: dials.into_iter().map(place_dial).collect(), more })
        }
        connection => connection_kind(connection),
    };
    m1::FromRelay { kind: Some(kind) }
}

/// A frame of the connection itself, rather than of listening and dials
/// ([`wire`] takes those).
fn connection_kind(frame: FromRelay) -> Kind {
    match frame {
        FromRelay::Challenge { nonce, capabilities } => {
            Kind::Challenge(m1::Challenge { nonce: nonce.to_vec(), capabilities: capabilities.names().to_vec() })
        }
        FromRelay::Proved { address: at, secret, keeps_place } => Kind::Proved(m1::Proved {
            address: Some(address(at)),
            secret: secret.0.to_vec(),
            keeps_place: u32::from(keeps_place),
        }),
        FromRelay::Refused(why) => Kind::Refused(m1::Refused { why: refusal(why) as i32 }),
        FromRelay::Limiting => Kind::Limiting(m1::Limiting {}),
        FromRelay::Pong { address: at } => Kind::Pong(m1::Pong { address: Some(address(at)) }),
        FromRelay::NotUnderstood { kind } => Kind::NotUnderstood(m1::NotUnderstood { field: kind }),
        FromRelay::Listening
        | FromRelay::NotListening(_)
        | FromRelay::Dialed { .. }
        | FromRelay::NotDialed { .. }
        | FromRelay::Arrived { .. }
        | FromRelay::Ended { .. }
        | FromRelay::Place { .. } => unreachable!("a frame of listening and dials, which `wire` takes itself"),
    }
}

/// The frame of `kind`; `None` when it misses what it needs or holds a
/// value out of range.
pub(super) fn own(kind: Kind) -> Option<FromRelay> {
    Some(match kind {
        Kind::Listening(m1::Listening {}) => FromRelay::Listening,
        Kind::NotListening(m1::NotListening { why }) => FromRelay::NotListening(own_listen_refusal(why)),
        Kind::Dialed(m1::Dialed { ask, dial }) => FromRelay::Dialed { ask, dial: DialId(dial) },
        Kind::NotDialed(m1::NotDialed { ask, why }) => FromRelay::NotDialed { ask, why: own_dial_refusal(why) },
        Kind::Arrived(m1::Arrived { dial, address }) => {
            FromRelay::Arrived { dial: DialId(dial), address: own_address(address)? }
        }
        Kind::Ended(m1::Ended { dial }) => FromRelay::Ended { dial: DialId(dial) },
        Kind::Place(m1::Place { listening, dials, more }) => {
            let dials = dials.into_iter().map(own_place_dial).collect::<Option<_>>()?;
            FromRelay::Place { listening, dials, more }
        }
        connection => return own_of_connection(connection),
    })
}

/// A frame of the connection itself, rather than of listening and dials
/// ([`own`] takes those).
fn own_of_connection(kind: Kind) -> Option<FromRelay> {
    Some(match kind {
        Kind::Challenge(challenge) => return own_challenge(challenge),
        Kind::Proved(proved) => return own_proved(proved),
        Kind::Refused(m1::Refused { why }) => FromRelay::Refused(own_refusal(why)),
        Kind::Limiting(m1::Limiting {}) => FromRelay::Limiting,
        Kind::Pong(m1::Pong { address }) => FromRelay::Pong { address: own_address(address)? },
        Kind::NotUnderstood(m1::NotUnderstood { field }) => FromRelay::NotUnderstood { kind: field },
        Kind::Listening(_)
        | Kind::NotListening(_)
        | Kind::Dialed(_)
        | Kind::NotDialed(_)
        | Kind::Arrived(_)
        | Kind::Ended(_)
        | Kind::Place(_) => unreachable!("a frame of listening and dials, which `own` takes itself"),
    })
}

/// A challenge, its capabilities kept as they came: bounds are the
/// machine's to check, which ends the connection on such a challenge.
fn own_challenge(challenge: m1::Challenge) -> Option<FromRelay> {
    let m1::Challenge { nonce, capabilities } = challenge;
    Some(FromRelay::Challenge { nonce: bytes32(nonce)?, capabilities: Capabilities::read(capabilities) })
}

fn own_proved(proved: m1::Proved) -> Option<FromRelay> {
    let m1::Proved { address, secret, keeps_place } = proved;
    Some(FromRelay::Proved {
        address: own_address(address)?,
        secret: Secret(bytes32(secret)?),
        keeps_place: u16::try_from(keeps_place).ok()?,
    })
}

pub(super) fn place_dial(dial: PlaceDial) -> m1::PlaceDial {
    let dial = match dial {
        PlaceDial::Asked { ask, dial, open } => m1::place_dial::Dial::Asked(m1::AskedDial { ask, dial: dial.0, open }),
        PlaceDial::Arrived { dial, address: at, open } => {
            m1::place_dial::Dial::Arrived(m1::ArrivedDial { dial: dial.0, address: Some(address(at)), open })
        }
    };
    m1::PlaceDial { dial: Some(dial) }
}

/// One of a place's dials; `None` for one of a kind this release doesn't
/// know, or none: a place said is whole or not at all.
fn own_place_dial(dial: m1::PlaceDial) -> Option<PlaceDial> {
    Some(match dial.dial? {
        m1::place_dial::Dial::Asked(m1::AskedDial { ask, dial, open }) => {
            PlaceDial::Asked { ask, dial: DialId(dial), open }
        }
        m1::place_dial::Dial::Arrived(m1::ArrivedDial { dial, address, open }) => {
            PlaceDial::Arrived { dial: DialId(dial), address: own_address(address)?, open }
        }
    })
}

fn refusal(why: Refused) -> m1::Refusal {
    match why {
        Refused::NotProved => m1::Refusal::NotProved,
        Refused::TooManyConnections => m1::Refusal::TooManyConnections,
        Refused::TooManyFromAddress => m1::Refusal::TooManyFromAddress,
        Refused::NotTakenOver => m1::Refusal::NotTakenOver,
        Refused::Unknown => m1::Refusal::Unspecified,
    }
}

fn own_refusal(why: i32) -> Refused {
    match m1::Refusal::try_from(why) {
        Ok(m1::Refusal::NotProved) => Refused::NotProved,
        Ok(m1::Refusal::TooManyConnections) => Refused::TooManyConnections,
        Ok(m1::Refusal::TooManyFromAddress) => Refused::TooManyFromAddress,
        Ok(m1::Refusal::NotTakenOver) => Refused::NotTakenOver,
        Ok(m1::Refusal::Unspecified) | Err(_) => Refused::Unknown,
    }
}

fn listen_refusal(why: ListenRefused) -> m1::ListenRefusal {
    match why {
        ListenRefused::AlreadyListening => m1::ListenRefusal::AlreadyListening,
        ListenRefused::Unknown => m1::ListenRefusal::Unspecified,
    }
}

fn own_listen_refusal(why: i32) -> ListenRefused {
    match m1::ListenRefusal::try_from(why) {
        Ok(m1::ListenRefusal::AlreadyListening) => ListenRefused::AlreadyListening,
        Ok(m1::ListenRefusal::Unspecified) | Err(_) => ListenRefused::Unknown,
    }
}

fn dial_refusal(why: DialRefused) -> m1::DialRefusal {
    match why {
        DialRefused::NobodyListening => m1::DialRefusal::NobodyListening,
        DialRefused::AlreadyDialed => m1::DialRefusal::AlreadyDialed,
        DialRefused::TooManyMachines => m1::DialRefusal::TooManyMachines,
        DialRefused::TooManyDials => m1::DialRefusal::TooManyDials,
        DialRefused::ListenerBusy => m1::DialRefusal::ListenerBusy,
        DialRefused::NoAnswer => m1::DialRefusal::NoAnswer,
        DialRefused::Unknown => m1::DialRefusal::Unspecified,
    }
}

fn own_dial_refusal(why: i32) -> DialRefused {
    match m1::DialRefusal::try_from(why) {
        Ok(m1::DialRefusal::NobodyListening) => DialRefused::NobodyListening,
        Ok(m1::DialRefusal::AlreadyDialed) => DialRefused::AlreadyDialed,
        Ok(m1::DialRefusal::TooManyMachines) => DialRefused::TooManyMachines,
        Ok(m1::DialRefusal::TooManyDials) => DialRefused::TooManyDials,
        Ok(m1::DialRefusal::ListenerBusy) => DialRefused::ListenerBusy,
        Ok(m1::DialRefusal::NoAnswer) => DialRefused::NoAnswer,
        Ok(m1::DialRefusal::Unspecified) | Err(_) => DialRefused::Unknown,
    }
}
