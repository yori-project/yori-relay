//! Legacy's frames and this crate's own types, each way. Legacy carries no
//! capabilities (a frame read lists none, and those written are left out)
//! and always says version 2, which nothing reads. A value legacy has no
//! words for, a reason this release doesn't know, is never said in it.

use super::frames as legacy;
use crate::capabilities::Capabilities;
use crate::frame::{DialId, DialRefused, FromRelay, ListenRefused, PlaceDial, Refused, ToRelay};
use crate::proof::KnownAs;
use crate::take_over::{Claim, Place, Proof, Secret};

/// What `Prove` and `Challenge` say in their `version` in legacy: the
/// relays of 0.4.38 refuse a proof that says another. Nothing else reads it.
pub(crate) const VERSION: u16 = 2;

/// A frame enum of this crate, as legacy writes it.
pub(crate) trait Legacy: Sized {
    type Frozen;
    /// Its kinds: a frame whose kind is past them is from a newer end.
    const KINDS: u32;
    /// It in legacy; `None` for what legacy has no words for.
    fn frozen(self) -> Option<Self::Frozen>;
    fn own(frozen: Self::Frozen) -> Self;
}

impl Legacy for ToRelay {
    type Frozen = legacy::ToRelay;
    const KINDS: u32 = 9;

    fn frozen(self) -> Option<legacy::ToRelay> {
        Some(match self {
            ToRelay::Prove { key, relay, signature, takes_over, capabilities: _ } => {
                let (relay, takes_over) = (known_as(relay), takes_over.map(claim));
                legacy::ToRelay::Prove { version: VERSION, key, relay, signature, takes_over }
            }
            ToRelay::Listen => legacy::ToRelay::Listen,
            ToRelay::Dial { ask, to } => legacy::ToRelay::Dial { ask, to },
            ToRelay::Cancel { ask } => legacy::ToRelay::Cancel { ask },
            ToRelay::Accept { dial } => legacy::ToRelay::Accept { dial: legacy::DialId(dial.0) },
            ToRelay::HangUp { dial } => legacy::ToRelay::HangUp { dial: legacy::DialId(dial.0) },
            ToRelay::Ping => legacy::ToRelay::Ping,
            ToRelay::HoldsSecret => legacy::ToRelay::HoldsSecret,
            ToRelay::Leaving => legacy::ToRelay::Leaving,
        })
    }

    fn own(frozen: legacy::ToRelay) -> ToRelay {
        match frozen {
            // Its version isn't read.
            legacy::ToRelay::Prove { version: _, key, relay, signature, takes_over } => ToRelay::Prove {
                key,
                relay: own_known_as(relay),
                signature,
                takes_over: takes_over.map(own_claim),
                capabilities: Capabilities::default(),
            },
            legacy::ToRelay::Listen => ToRelay::Listen,
            legacy::ToRelay::Dial { ask, to } => ToRelay::Dial { ask, to },
            legacy::ToRelay::Cancel { ask } => ToRelay::Cancel { ask },
            legacy::ToRelay::Accept { dial } => ToRelay::Accept { dial: DialId(dial.0) },
            legacy::ToRelay::HangUp { dial } => ToRelay::HangUp { dial: DialId(dial.0) },
            legacy::ToRelay::Ping => ToRelay::Ping,
            legacy::ToRelay::HoldsSecret => ToRelay::HoldsSecret,
            legacy::ToRelay::Leaving => ToRelay::Leaving,
        }
    }
}

impl Legacy for FromRelay {
    type Frozen = legacy::FromRelay;
    const KINDS: u32 = 13;

    fn frozen(self) -> Option<legacy::FromRelay> {
        Some(match self {
            FromRelay::Listening => legacy::FromRelay::Listening,
            FromRelay::NotListening(why) => legacy::FromRelay::NotListening(listen_refused(why)?),
            FromRelay::Dialed { ask, dial } => legacy::FromRelay::Dialed { ask, dial: legacy::DialId(dial.0) },
            FromRelay::NotDialed { ask, why } => legacy::FromRelay::NotDialed { ask, why: dial_refused(why)? },
            FromRelay::Arrived { dial, address } => {
                legacy::FromRelay::Arrived { dial: legacy::DialId(dial.0), address }
            }
            FromRelay::Ended { dial } => legacy::FromRelay::Ended { dial: legacy::DialId(dial.0) },
            FromRelay::Place { listening, dials, more } => {
                legacy::FromRelay::Place { listening, dials: dials.into_iter().map(place_dial).collect(), more }
            }
            connection => return frozen_of_connection(connection),
        })
    }

    fn own(frozen: legacy::FromRelay) -> FromRelay {
        match frozen {
            legacy::FromRelay::Listening => FromRelay::Listening,
            legacy::FromRelay::NotListening(legacy::ListenRefused::AlreadyListening) => {
                FromRelay::NotListening(ListenRefused::AlreadyListening)
            }
            legacy::FromRelay::Dialed { ask, dial } => FromRelay::Dialed { ask, dial: DialId(dial.0) },
            legacy::FromRelay::NotDialed { ask, why } => FromRelay::NotDialed { ask, why: own_dial_refused(why) },
            legacy::FromRelay::Arrived { dial, address } => FromRelay::Arrived { dial: DialId(dial.0), address },
            legacy::FromRelay::Ended { dial } => FromRelay::Ended { dial: DialId(dial.0) },
            legacy::FromRelay::Place { listening, dials, more } => {
                FromRelay::Place { listening, dials: dials.into_iter().map(own_place_dial).collect(), more }
            }
            connection => own_of_connection(connection),
        }
    }
}

/// A frame of the connection itself, rather than of listening and dials
/// ([`Legacy::frozen`] takes those), in legacy.
fn frozen_of_connection(frame: FromRelay) -> Option<legacy::FromRelay> {
    Some(match frame {
        FromRelay::Challenge { nonce, capabilities: _ } => legacy::FromRelay::Challenge { version: VERSION, nonce },
        FromRelay::Proved { address, secret, keeps_place } => {
            legacy::FromRelay::Proved { address, secret: legacy::Secret(secret.0), keeps_place }
        }
        FromRelay::Refused(why) => legacy::FromRelay::Refused(refused(why)?),
        FromRelay::Limiting => legacy::FromRelay::Limiting,
        FromRelay::Pong { address } => legacy::FromRelay::Pong { address },
        FromRelay::NotUnderstood { kind } => legacy::FromRelay::NotUnderstood { kind },
        FromRelay::Listening
        | FromRelay::NotListening(_)
        | FromRelay::Dialed { .. }
        | FromRelay::NotDialed { .. }
        | FromRelay::Arrived { .. }
        | FromRelay::Ended { .. }
        | FromRelay::Place { .. } => unreachable!("a frame of listening and dials, which `frozen` takes itself"),
    })
}

/// A frame of the connection itself, rather than of listening and dials
/// ([`Legacy::own`] takes those), as this crate's own.
fn own_of_connection(frozen: legacy::FromRelay) -> FromRelay {
    match frozen {
        // Its version isn't read.
        legacy::FromRelay::Challenge { version: _, nonce } => {
            FromRelay::Challenge { nonce, capabilities: Capabilities::default() }
        }
        legacy::FromRelay::Proved { address, secret, keeps_place } => {
            FromRelay::Proved { address, secret: Secret(secret.0), keeps_place }
        }
        legacy::FromRelay::Refused(why) => FromRelay::Refused(own_refused(why)),
        legacy::FromRelay::Limiting => FromRelay::Limiting,
        legacy::FromRelay::Pong { address } => FromRelay::Pong { address },
        legacy::FromRelay::NotUnderstood { kind } => FromRelay::NotUnderstood { kind },
        legacy::FromRelay::Listening
        | legacy::FromRelay::NotListening(_)
        | legacy::FromRelay::Dialed { .. }
        | legacy::FromRelay::NotDialed { .. }
        | legacy::FromRelay::Arrived { .. }
        | legacy::FromRelay::Ended { .. }
        | legacy::FromRelay::Place { .. } => unreachable!("a frame of listening and dials, which `own` takes itself"),
    }
}

fn known_as(relay: KnownAs) -> legacy::KnownAs {
    match relay {
        KnownAs::Name(name) => legacy::KnownAs::Name(name),
        KnownAs::Pin(pin) => legacy::KnownAs::Pin(pin),
    }
}

fn own_known_as(relay: legacy::KnownAs) -> KnownAs {
    match relay {
        legacy::KnownAs::Name(name) => KnownAs::Name(name),
        legacy::KnownAs::Pin(pin) => KnownAs::Pin(pin),
    }
}

fn claim(claim: Claim) -> legacy::Claim {
    legacy::Claim { place: legacy::Place(claim.place.0), proof: legacy::Proof(claim.proof.0), number: claim.number }
}

fn own_claim(claim: legacy::Claim) -> Claim {
    Claim { place: Place(claim.place.0), proof: Proof(claim.proof.0), number: claim.number }
}

fn refused(why: Refused) -> Option<legacy::Refused> {
    Some(match why {
        Refused::NotProved => legacy::Refused::NotProved,
        Refused::TooManyConnections => legacy::Refused::TooManyConnections,
        Refused::TooManyFromAddress => legacy::Refused::TooManyFromAddress,
        Refused::NotTakenOver => legacy::Refused::NotTakenOver,
        Refused::Unknown => return None,
    })
}

fn own_refused(why: legacy::Refused) -> Refused {
    match why {
        legacy::Refused::Version { .. } => Refused::Unknown,
        legacy::Refused::NotProved => Refused::NotProved,
        legacy::Refused::TooManyConnections => Refused::TooManyConnections,
        legacy::Refused::TooManyFromAddress => Refused::TooManyFromAddress,
        legacy::Refused::NotTakenOver => Refused::NotTakenOver,
    }
}

fn listen_refused(why: ListenRefused) -> Option<legacy::ListenRefused> {
    match why {
        ListenRefused::AlreadyListening => Some(legacy::ListenRefused::AlreadyListening),
        ListenRefused::Unknown => None,
    }
}

fn dial_refused(why: DialRefused) -> Option<legacy::DialRefused> {
    Some(match why {
        DialRefused::NobodyListening => legacy::DialRefused::NobodyListening,
        DialRefused::AlreadyDialed => legacy::DialRefused::AlreadyDialed,
        DialRefused::TooManyMachines => legacy::DialRefused::TooManyMachines,
        DialRefused::TooManyDials => legacy::DialRefused::TooManyDials,
        DialRefused::ListenerBusy => legacy::DialRefused::ListenerBusy,
        DialRefused::NoAnswer => legacy::DialRefused::NoAnswer,
        DialRefused::Unknown => return None,
    })
}

fn own_dial_refused(why: legacy::DialRefused) -> DialRefused {
    match why {
        legacy::DialRefused::NobodyListening => DialRefused::NobodyListening,
        legacy::DialRefused::AlreadyDialed => DialRefused::AlreadyDialed,
        legacy::DialRefused::TooManyMachines => DialRefused::TooManyMachines,
        legacy::DialRefused::TooManyDials => DialRefused::TooManyDials,
        legacy::DialRefused::ListenerBusy => DialRefused::ListenerBusy,
        legacy::DialRefused::NoAnswer => DialRefused::NoAnswer,
    }
}

fn place_dial(dial: PlaceDial) -> legacy::PlaceDial {
    match dial {
        PlaceDial::Asked { ask, dial, open } => legacy::PlaceDial::Asked { ask, dial: legacy::DialId(dial.0), open },
        PlaceDial::Arrived { dial, address, open } => {
            legacy::PlaceDial::Arrived { dial: legacy::DialId(dial.0), address, open }
        }
    }
}

fn own_place_dial(dial: legacy::PlaceDial) -> PlaceDial {
    match dial {
        legacy::PlaceDial::Asked { ask, dial, open } => PlaceDial::Asked { ask, dial: DialId(dial.0), open },
        legacy::PlaceDial::Arrived { dial, address, open } => {
            PlaceDial::Arrived { dial: DialId(dial.0), address, open }
        }
    }
}
