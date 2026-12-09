//! How a connection's major encodes this crate's frames, and reads them:
//! the one place a frame becomes bytes on the stream, or bytes a frame.

use super::{FromRelay, PLACE_DIALS, PlaceDial, ToRelay, Wire};
use crate::major::Major;
use crate::{legacy, major_one};

/// What one frame from the stream is, as its connection's major reads it.
#[derive(Debug, PartialEq, Eq)]
pub enum Decoded<F> {
    Frame(Wire<F>),
    /// A control frame of a kind this end doesn't know, from a newer end:
    /// its kind's number in that major.
    Unknown {
        kind: u32,
    },
    /// No frame: bytes that can't be read, a frame of a known kind missing
    /// what it needs or holding a value out of range, or bytes after one.
    Unreadable,
}

/// A frame enum, [`ToRelay`] or [`FromRelay`], as each major encodes it.
pub trait Coded: Sized {
    /// `wire`'s bytes in `major`; `None` for what that major has no words
    /// for (a reason this release doesn't know, in legacy), which is never
    /// said.
    fn encode(wire: Wire<Self>, major: Major) -> Option<Vec<u8>>;

    /// What `bytes`, one frame from the stream, are in `major`.
    fn decode(bytes: &[u8], major: Major) -> Decoded<Self>;
}

impl Coded for ToRelay {
    fn encode(wire: Wire<ToRelay>, major: Major) -> Option<Vec<u8>> {
        match major {
            Major::Legacy => legacy::encode(wire),
            Major::One => Some(major_one::encode_to_relay(wire)),
        }
    }

    fn decode(bytes: &[u8], major: Major) -> Decoded<ToRelay> {
        match major {
            Major::Legacy => legacy::decode(bytes),
            Major::One => major_one::decode_to_relay(bytes),
        }
    }
}

impl Coded for FromRelay {
    fn encode(wire: Wire<FromRelay>, major: Major) -> Option<Vec<u8>> {
        match major {
            Major::Legacy => legacy::encode(wire),
            Major::One => Some(major_one::encode_from_relay(wire)),
        }
    }

    fn decode(bytes: &[u8], major: Major) -> Decoded<FromRelay> {
        match major {
            Major::Legacy => legacy::decode(bytes),
            Major::One => major_one::decode_from_relay(bytes),
        }
    }
}

/// What a place taken over has, as frames of `major` say it: whether it
/// `listening`, and its `dials`, in as many [`FromRelay::Place`] as they
/// take, the last with `more: false` (one, with none). Legacy names at
/// most [`PLACE_DIALS`] in each, as 0.1.0 does; major 1 as many as its
/// frame holds, by their encoded size, so a field added to a dial never
/// pushes a frame past its limit.
pub fn place_said(listening: bool, dials: &[PlaceDial], major: Major) -> Vec<FromRelay> {
    let chunks = match major {
        Major::Legacy => dials.chunks(PLACE_DIALS).collect(),
        Major::One => major_one::place_chunks(listening, dials),
    };
    let chunks: Vec<&[PlaceDial]> = if chunks.is_empty() { vec![&[]] } else { chunks };
    let last = chunks.len() - 1;
    let frame =
        |(at, chunk): (usize, &&[PlaceDial])| FromRelay::Place { listening, dials: chunk.to_vec(), more: at < last };
    chunks.iter().enumerate().map(frame).collect()
}
