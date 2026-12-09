//! The protocol majors this release speaks, and how a connection settles
//! one before its first frame (protocol.md, "Protocol majors"): over QUIC
//! by its application protocol name, over TLS on TCP by the request's
//! `Upgrade`. Within a major the protocol changes only by addition, so no
//! frame carries a version.

/// A protocol major this release speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Major {
    /// The protocol of release 0.1.0, which the relay deployed then and the
    /// machines of Yori 0.1.1 speak: numbered 0, and spoken byte for byte
    /// as they speak it.
    Legacy,
    /// Major 1, in Protocol Buffers (`proto/yori/relay/m1`).
    One,
}

/// The majors this release speaks, newest first: the order a relay lists
/// them in, so the newest both ends speak is settled.
pub const SPOKEN: [Major; 2] = [Major::One, Major::Legacy];

/// The QUIC name a connection settles when the two ends speak no major in
/// common: the relay then says which it speaks ([`crate::majors`]).
pub const NO_MAJOR_IN_COMMON: &[u8] = b"yori-majors";

/// What a major's name is before its number: `yori-relay/1`. Legacy's
/// name is this alone.
const NAME: &str = "yori-relay";

impl Major {
    /// The major's number: legacy is 0.
    pub fn number(self) -> u8 {
        match self {
            Major::Legacy => 0,
            Major::One => 1,
        }
    }

    /// The major numbered `number`, if this release speaks it.
    pub fn numbered(number: u8) -> Option<Major> {
        SPOKEN.into_iter().find(|major| major.number() == number)
    }

    /// Its name, the same as a QUIC application protocol name and as an
    /// `Upgrade` token: `yori-relay` for legacy, `yori-relay/<n>` after.
    pub fn name(self) -> String {
        match self {
            Major::Legacy => NAME.to_string(),
            major => format!("{NAME}/{}", major.number()),
        }
    }

    /// The major `name` names, if this release speaks it.
    pub fn named(name: &[u8]) -> Option<Major> {
        number_named(name).and_then(Major::numbered)
    }
}

/// The QUIC names an end of this release lists for `majors`, newest
/// first, then [`NO_MAJOR_IN_COMMON`]. A relay's list decides: the TLS
/// library takes the first of its names the other end offered.
pub fn quic_names(majors: &[Major]) -> Vec<Vec<u8>> {
    let names = majors.iter().map(|major| major.name().into_bytes());
    names.chain([NO_MAJOR_IN_COMMON.to_vec()]).collect()
}

/// The number of the major `name` names, whether this release speaks it
/// or not: `yori-relay` is 0 and `yori-relay/<n>` is n (`n` written as a
/// number from 1, without leading zeros, at most 255). Anything else is
/// no major's name.
pub fn number_named(name: &[u8]) -> Option<u8> {
    let name = std::str::from_utf8(name).ok()?;
    let rest = name.strip_prefix(NAME)?;
    if rest.is_empty() {
        return Some(0);
    }
    let digits = rest.strip_prefix('/')?;
    let plain = digits.bytes().all(|byte| byte.is_ascii_digit()) && !digits.starts_with('0');
    plain.then(|| digits.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_major_is_named_as_both_transports_settle_it() {
        assert_eq!((Major::Legacy.name(), Major::One.name()), ("yori-relay".to_string(), "yori-relay/1".to_string()));
        assert_eq!(quic_names(&SPOKEN), [&b"yori-relay/1"[..], b"yori-relay", b"yori-majors"]);
        for major in SPOKEN {
            assert_eq!(Major::named(major.name().as_bytes()), Some(major));
            assert_eq!(Major::numbered(major.number()), Some(major));
        }
    }

    #[test]
    fn only_a_majors_name_has_a_number() {
        assert_eq!(number_named(b"yori-relay/7"), Some(7));
        assert_eq!(number_named(b"yori-relay/255"), Some(255));
        assert_eq!(Major::named(b"yori-relay/7"), None, "a major this release doesn't speak");
        for other in
            [&b"yori-relay/"[..], b"yori-relay/01", b"yori-relay/256", b"yori-relay/+1", b"Yori-Relay", b"yori-majors"]
        {
            assert_eq!(number_named(other), None, "{}", String::from_utf8_lossy(other));
        }
    }
}
