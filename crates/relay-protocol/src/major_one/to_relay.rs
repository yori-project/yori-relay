//! What a machine says, in major 1 and as this crate's own, each way.

use super::m1::{self, to_relay::Kind};
use super::values::{bytes32, claim, known_as, own_claim, own_known_as};
use crate::capabilities::Capabilities;
use crate::frame::{DialId, ToRelay};

/// The field numbers of `ToRelay`'s kinds this release knows: a field
/// past them is a kind from a newer machine.
pub(super) const KINDS: &[u32] = &[1, 2, 3, 4, 5, 6, 7, 8, 9];

pub(super) fn wire(frame: ToRelay) -> m1::ToRelay {
    let kind = match frame {
        ToRelay::Prove { key, relay, signature, takes_over, capabilities } => Kind::Prove(m1::Prove {
            key: key.to_vec(),
            relay: Some(known_as(relay)),
            signature,
            takes_over: takes_over.map(claim),
            capabilities: capabilities.names().to_vec(),
        }),
        ToRelay::Listen => Kind::Listen(m1::Listen {}),
        ToRelay::Dial { ask, to } => Kind::Dial(m1::Dial { ask, to: to.to_vec() }),
        ToRelay::Cancel { ask } => Kind::Cancel(m1::Cancel { ask }),
        ToRelay::Accept { dial } => Kind::Accept(m1::Accept { dial: dial.0 }),
        ToRelay::HangUp { dial } => Kind::HangUp(m1::HangUp { dial: dial.0 }),
        ToRelay::Ping => Kind::Ping(m1::Ping {}),
        ToRelay::HoldsSecret => Kind::HoldsSecret(m1::HoldsSecret {}),
        ToRelay::Leaving => Kind::Leaving(m1::Leaving {}),
    };
    m1::ToRelay { kind: Some(kind) }
}

/// The frame of `kind`; `None` when it misses what it needs or holds a
/// value out of range.
pub(super) fn own(kind: Kind) -> Option<ToRelay> {
    Some(match kind {
        Kind::Prove(prove) => return own_prove(prove),
        Kind::Listen(m1::Listen {}) => ToRelay::Listen,
        Kind::Dial(m1::Dial { ask, to }) => ToRelay::Dial { ask, to: bytes32(to)? },
        Kind::Cancel(m1::Cancel { ask }) => ToRelay::Cancel { ask },
        Kind::Accept(m1::Accept { dial }) => ToRelay::Accept { dial: DialId(dial) },
        Kind::HangUp(m1::HangUp { dial }) => ToRelay::HangUp { dial: DialId(dial) },
        Kind::Ping(m1::Ping {}) => ToRelay::Ping,
        Kind::HoldsSecret(m1::HoldsSecret {}) => ToRelay::HoldsSecret,
        Kind::Leaving(m1::Leaving {}) => ToRelay::Leaving,
    })
}

/// A proof, with its key, how it names the relay, and its claim when it
/// takes a place over. Its capabilities are kept as they came: bounds are
/// the relay's to check, which refuses such a proof.
fn own_prove(prove: m1::Prove) -> Option<ToRelay> {
    let m1::Prove { key, relay, signature, takes_over, capabilities } = prove;
    Some(ToRelay::Prove {
        key: bytes32(key)?,
        relay: own_known_as(relay)?,
        signature,
        takes_over: match takes_over {
            Some(claim) => Some(own_claim(claim)?),
            None => None,
        },
        capabilities: Capabilities::read(capabilities),
    })
}
