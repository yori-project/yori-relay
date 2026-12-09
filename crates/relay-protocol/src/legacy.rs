//! **Legacy**, the major before major 1: the protocol of release 0.1.0,
//! which the deployed relay and every machine on Yori 0.1.1 speak, spoken
//! here byte for byte as they speak it. Its frames are postcard values
//! ([`frames`], frozen), so a new kind is one after the last: a control
//! frame whose kind is past this end's last is from a newer end, and is
//! told apart from bytes that are no frame ([`decode`]).
//!
//! Legacy is dropped by the first release after major 2 ships; until then
//! nothing here changes, and `golden/0.1.0/` holds it to 0.1.0's bytes.

mod frames;
mod own;

pub(crate) use own::Legacy;

use crate::frame::{DialId, Wire};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// `wire` as legacy writes it; `None` for what legacy has no words for.
pub(crate) fn encode<F: Legacy>(wire: Wire<F>) -> Option<Vec<u8>>
where
    F::Frozen: Serialize,
{
    let frozen = match wire {
        Wire::Control(frame) => frames::Wire::Control(frame.frozen()?),
        Wire::Packet { dial, packet } => frames::Wire::Packet { dial: frames::DialId(dial.0), packet },
    };
    postcard::to_stdvec(&frozen).ok()
}

/// What `bytes`, one frame from the stream, are in legacy: a frame, a
/// control frame of a kind past `F`'s last, or bytes that are no frame
/// (a frame of a known kind that can't be read, or bytes after one).
pub(crate) fn decode<F: Legacy>(bytes: &[u8]) -> crate::frame::Decoded<F>
where
    F::Frozen: DeserializeOwned,
{
    use crate::frame::Decoded;
    match postcard::take_from_bytes::<frames::Wire<F::Frozen>>(bytes) {
        Ok((frames::Wire::Control(frame), [])) => Decoded::Frame(Wire::Control(F::own(frame))),
        Ok((frames::Wire::Packet { dial, packet }, [])) => {
            Decoded::Frame(Wire::Packet { dial: DialId(dial.0), packet })
        }
        _ => unknown_kind::<F>(bytes).map_or(Decoded::Unreadable, |kind| Decoded::Unknown { kind }),
    }
}

/// The kind of the control frame in `frame`, when it is one of a kind
/// past `F`'s last: `frame` couldn't be read as a frame, and starts as a
/// control frame (`Wire::Control`, 0) does, then a kind's number. Postcard
/// reads both numbers, so they are read as every number on the wire is.
fn unknown_kind<F: Legacy>(frame: &[u8]) -> Option<u32> {
    const CONTROL: u32 = 0;
    match postcard::take_from_bytes::<(u32, u32)>(frame) {
        Ok(((CONTROL, kind), _)) if kind >= F::KINDS => Some(kind),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
