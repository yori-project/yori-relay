//! How many kinds of control frame each end knows, and how a frame of a
//! kind this end doesn't know is told from bytes that are no frame.
//! A new ability is a new kind after the last, so a frame whose kind is
//! past this end's last came from a newer end, and is passed over or
//! answered rather than ending the connection.

use super::{FromRelay, ToRelay};

/// How many kinds a frame enum has: its variants, numbered from 0 in the
/// order declared, as postcard writes them.
pub trait Kinds {
    const COUNT: u32;
}

impl Kinds for ToRelay {
    const COUNT: u32 = 9;
}

impl Kinds for FromRelay {
    const COUNT: u32 = 13;
}

/// The kind of the control frame in `frame`, when it is one of a kind
/// past `F`'s last: `frame` couldn't be read as a frame, and starts as a
/// control frame ([`super::Wire::Control`], 0) does, then a kind's
/// number. Postcard reads both numbers, so they are read as every number
/// on the wire is.
pub(crate) fn unknown_kind<F: Kinds>(frame: &[u8]) -> Option<u32> {
    const CONTROL: u32 = 0;
    match postcard::take_from_bytes::<(u32, u32)>(frame) {
        Ok(((CONTROL, kind), _)) if kind >= F::COUNT => Some(kind),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{DialId, DialRefused, ListenRefused, Refused, Wire};
    use crate::proof::KnownAs;
    use crate::take_over::Secret;
    use serde::Serialize;
    use serde::de::DeserializeOwned;

    /// Every kind's number, with no wildcard: a kind added without an arm
    /// here doesn't compile.
    fn to_relay_number(frame: &ToRelay) -> u32 {
        match frame {
            ToRelay::Prove { .. } => 0,
            ToRelay::Listen => 1,
            ToRelay::Dial { .. } => 2,
            ToRelay::Cancel { .. } => 3,
            ToRelay::Accept { .. } => 4,
            ToRelay::HangUp { .. } => 5,
            ToRelay::Ping => 6,
            ToRelay::HoldsSecret => 7,
            ToRelay::Leaving => 8,
        }
    }

    fn from_relay_number(frame: &FromRelay) -> u32 {
        match frame {
            FromRelay::Challenge { .. } => 0,
            FromRelay::Proved { .. } => 1,
            FromRelay::Refused(_) => 2,
            FromRelay::Listening => 3,
            FromRelay::NotListening(_) => 4,
            FromRelay::Dialed { .. } => 5,
            FromRelay::NotDialed { .. } => 6,
            FromRelay::Arrived { .. } => 7,
            FromRelay::Ended { .. } => 8,
            FromRelay::Limiting => 9,
            FromRelay::Pong { .. } => 10,
            FromRelay::Place { .. } => 11,
            FromRelay::NotUnderstood { .. } => 12,
        }
    }

    /// Each example is written as its arm's number says, and the examples
    /// are exactly the kinds `0..COUNT`.
    fn examples_are_every_kind<F: Kinds + Serialize>(examples: &[F], number: fn(&F) -> u32) {
        let mut written: Vec<u32> = examples
            .iter()
            .map(|example| {
                let bytes = postcard::to_stdvec(&Wire::Control(example)).unwrap();
                let ((_, kind), _) = postcard::take_from_bytes::<(u32, u32)>(&bytes).unwrap();
                assert_eq!(kind, number(example), "written as another kind than its arm's");
                kind
            })
            .collect();
        written.sort_unstable();
        assert_eq!(written, (0..F::COUNT).collect::<Vec<_>>());
    }

    /// Postcard alone, with no example: the kind `COUNT` is no variant,
    /// and the kind before it is one.
    fn count_is_one_past_the_last_variant<F: Kinds + DeserializeOwned + std::fmt::Debug>() {
        let past = postcard::to_stdvec(&F::COUNT).unwrap();
        assert_eq!(postcard::from_bytes::<F>(&past).unwrap_err(), postcard::Error::SerdeDeCustom);
        let last = postcard::to_stdvec(&(F::COUNT - 1)).unwrap();
        assert_ne!(postcard::from_bytes::<F>(&last).err(), Some(postcard::Error::SerdeDeCustom));
    }

    #[test]
    fn every_kind_a_machine_sends_is_counted() {
        let prove = ToRelay::Prove {
            version: 2,
            key: [1; 32],
            relay: KnownAs::Pin([2; 32]),
            signature: Vec::new(),
            takes_over: None,
        };
        let examples = [
            prove,
            ToRelay::Listen,
            ToRelay::Dial { ask: 1, to: [3; 32] },
            ToRelay::Cancel { ask: 1 },
            ToRelay::Accept { dial: DialId(1) },
            ToRelay::HangUp { dial: DialId(1) },
            ToRelay::Ping,
            ToRelay::HoldsSecret,
            ToRelay::Leaving,
        ];
        examples_are_every_kind(&examples, to_relay_number);
        count_is_one_past_the_last_variant::<ToRelay>();
    }

    #[test]
    fn every_kind_a_relay_sends_is_counted() {
        let address = "192.0.2.1:9".parse().unwrap();
        let examples = [
            FromRelay::Challenge { version: 2, nonce: [1; 32] },
            FromRelay::Proved { address, secret: Secret::new().unwrap(), keeps_place: 1 },
            FromRelay::Refused(Refused::NotProved),
            FromRelay::Listening,
            FromRelay::NotListening(ListenRefused::AlreadyListening),
            FromRelay::Dialed { ask: 1, dial: DialId(1) },
            FromRelay::NotDialed { ask: 1, why: DialRefused::NoAnswer },
            FromRelay::Arrived { dial: DialId(1), address },
            FromRelay::Ended { dial: DialId(1) },
            FromRelay::Limiting,
            FromRelay::Pong { address },
            FromRelay::Place { listening: false, dials: Vec::new(), more: false },
            FromRelay::NotUnderstood { kind: ToRelay::COUNT },
        ];
        examples_are_every_kind(&examples, from_relay_number);
        count_is_one_past_the_last_variant::<FromRelay>();
    }

    #[test]
    fn not_understood_keeps_its_bytes() {
        // Read by machines of every release after it: never changed.
        let frame = Wire::Control(FromRelay::NotUnderstood { kind: 200 });
        assert_eq!(postcard::to_stdvec(&frame).unwrap(), [0x00, 0x0c, 0xc8, 0x01]);
    }

    #[test]
    fn only_a_control_frame_of_a_kind_past_the_last_is_an_unknown_kind() {
        let unknown = |bytes: &[u8]| unknown_kind::<ToRelay>(bytes);
        // A control frame of kind 9, then 300, with fields this end can't
        // read.
        assert_eq!(unknown(&[0, 9, 0xff, 0xff]), Some(9));
        assert_eq!(unknown(&[0, 0xac, 0x02]), Some(300));
        // A known kind, a packet, a `Wire` variant past both, and garbage.
        assert_eq!(unknown(&[0, 8, 1]), None);
        assert_eq!(unknown(&[1, 9]), None);
        assert_eq!(unknown(&[2, 9]), None);
        assert_eq!(unknown(&[0]), None);
        assert_eq!(unknown(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff]), None);
    }
}
