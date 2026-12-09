//! A kind this release doesn't know arrives as its message's `oneof`
//! unset, since the library skips fields it doesn't know: its field's number
//! is found here, by reading the message's tags once more.

use prost::encoding::{DecodeContext, decode_key, skip_field};

/// The number of the first field in `message` that isn't among `known`;
/// 0 when every field is known, or there is none.
pub(super) fn first(message: &[u8], known: &[u32]) -> u32 {
    let mut rest = message;
    while !rest.is_empty() {
        let Ok((field, wire_type)) = decode_key(&mut rest) else { break };
        if !known.contains(&field) {
            return field;
        }
        if skip_field(wire_type, field, &mut rest, DecodeContext::default()).is_err() {
            break;
        }
    }
    0
}
