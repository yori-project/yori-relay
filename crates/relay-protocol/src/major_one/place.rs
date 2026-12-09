//! A place said in major 1: its dials split into as few `Place` frames as
//! hold them, by their encoded size, in one pass.

use super::from_relay::place_dial;
use super::m1;
use crate::frame::{MAX_FRAME, PlaceDial};
use prost::Message as _;
use prost::encoding::encoded_len_varint;

/// `dials` in chunks, each as many as one `Place` frame holds with
/// `listening` and `more` set: the frame's limit, [`MAX_FRAME`], is never
/// passed. Each dial is measured once, as it is added to a running size,
/// so a relay telling a place of many dials under its table's lock does
/// work in proportion to them.
pub(crate) fn place_chunks(listening: bool, dials: &[PlaceDial]) -> Vec<&[PlaceDial]> {
    let sizes = PlaceSizes::new(listening);
    let mut chunks = Vec::new();
    let (mut start, mut place) = (0, sizes.empty);
    for (at, dial) in dials.iter().enumerate() {
        let dial = sizes.dial(*dial);
        if at > start && sizes.frame(place + dial) > MAX_FRAME {
            chunks.push(&dials[start..at]);
            (start, place) = (at, sizes.empty);
        }
        place += dial;
    }
    if start < dials.len() {
        chunks.push(&dials[start..]);
    }
    chunks
}

/// What a `Place` frame's size is made of, beside its dials: each
/// measured once from the generated types, so a field's number is never
/// written here a second time.
struct PlaceSizes {
    /// A `Place` with no dials, `listening` as given and `more` set.
    empty: usize,
    /// The tag of a dial in a `Place`.
    dial_tag: usize,
    /// The tag of the `Place` in a `FromRelay`.
    place_tag: usize,
    /// The tag of the control frame in a `RelayFrame`.
    control_tag: usize,
}

impl PlaceSizes {
    fn new(listening: bool) -> PlaceSizes {
        let place = m1::Place { listening, dials: Vec::new(), more: true };
        let empty = place.encoded_len();
        let one_dial = m1::Place { listening: false, dials: vec![m1::PlaceDial::default()], more: false };
        let dial_tag = one_dial.encoded_len() - encoded_len_varint(0);
        let from_relay = m1::FromRelay { kind: Some(m1::from_relay::Kind::Place(place)) };
        let place_tag = from_relay.encoded_len() - with_length(empty);
        let control = m1::relay_frame::Frame::Control(from_relay.encode_to_vec());
        let frame = m1::RelayFrame { frame: Some(control) }.encoded_len();
        let control_tag = frame - with_length(from_relay.encoded_len());
        PlaceSizes { empty, dial_tag, place_tag, control_tag }
    }

    /// What `dial` adds to a `Place`.
    fn dial(&self, dial: PlaceDial) -> usize {
        self.dial_tag + with_length(place_dial(dial).encoded_len())
    }

    /// The bytes of a whole frame whose `Place` is `place` bytes.
    fn frame(&self, place: usize) -> usize {
        let from_relay = self.place_tag + with_length(place);
        self.control_tag + with_length(from_relay)
    }
}

/// A message of `length` bytes with its length before it.
fn with_length(length: usize) -> usize {
    encoded_len_varint(length as u64) + length
}
