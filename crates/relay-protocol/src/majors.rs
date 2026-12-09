//! The **majors answer**: what a relay says on a connection that settled
//! no major in common ([`crate::major::NO_MAJOR_IN_COMMON`] over QUIC, or
//! `426` over TCP), so the side to update can be named. Over QUIC it is
//! one frame whose layout every Yori protocol shares and never changes in
//! any major: a big-endian `u32` length, `YORI`, the lowest and the highest
//! major as a byte each, a big-endian `u16` length and a release in UTF-8
//! (at most [`MAX_RELEASE`] bytes). A relay sends its release empty: anyone
//! may ask before proving a key, and the majors alone name the side to
//! update.

use crate::major::SPOKEN;
use tokio::io::{AsyncRead, AsyncReadExt as _};

/// The majors a relay speaks, from its majors answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Majors {
    pub lowest: u8,
    pub highest: u8,
    /// The release it said, which a relay leaves empty.
    pub release: String,
}

/// What every majors answer starts with, after its length.
const MAGIC: &[u8; 4] = b"YORI";

/// The most bytes of the release in a majors answer.
pub const MAX_RELEASE: usize = 64;

/// The most a majors answer's length says: its magic, two majors, the
/// release's length and the longest release.
pub const MAX_LENGTH: usize = MAGIC.len() + 2 + 2 + MAX_RELEASE;

/// Which side must be updated for two ends to speak a major in common.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToUpdate {
    /// The relay speaks only majors older than this machine's.
    TheRelay,
    /// The relay speaks only majors newer than this machine's.
    ThisMachine,
}

impl Majors {
    /// What this release speaks, as a relay of it says so.
    pub fn spoken_here() -> Majors {
        // Newest first.
        let (highest, lowest) = (SPOKEN[0].number(), SPOKEN[SPOKEN.len() - 1].number());
        Majors { lowest, highest, release: String::new() }
    }

    /// Which side must be updated, the relay speaking these and this
    /// machine what this release speaks; `None` when they have one in
    /// common after all.
    pub fn to_update(&self) -> Option<ToUpdate> {
        let here = Majors::spoken_here();
        if self.highest < here.lowest {
            Some(ToUpdate::TheRelay)
        } else if self.lowest > here.highest {
            Some(ToUpdate::ThisMachine)
        } else {
            None
        }
    }

    /// The answer's bytes, its length first; `None` for a release longer
    /// than [`MAX_RELEASE`].
    pub fn encode(&self) -> Option<Vec<u8>> {
        let release = self.release.as_bytes();
        let release_length = u16::try_from(release.len()).ok().filter(|_| release.len() <= MAX_RELEASE)?;
        let body = [&MAGIC[..], &[self.lowest, self.highest], &release_length.to_be_bytes(), release].concat();
        let length = u32::try_from(body.len()).ok()?;
        Some([&length.to_be_bytes()[..], &body].concat())
    }

    /// Read a majors answer from `read`: refused when its length says more
    /// than [`MAX_LENGTH`], or it isn't one.
    pub async fn read(read: &mut (impl AsyncRead + Unpin)) -> Result<Majors, NotMajors> {
        let length = read.read_u32().await.map_err(|_| NotMajors::Cut)?;
        let length = usize::try_from(length).ok().filter(|length| *length <= MAX_LENGTH).ok_or(NotMajors::TooLong)?;
        let mut body = vec![0u8; length];
        read.read_exact(&mut body).await.map_err(|_| NotMajors::Cut)?;
        Majors::decode(&body).ok_or(NotMajors::Malformed)
    }

    /// The answer in `body`, the bytes after its length.
    fn decode(body: &[u8]) -> Option<Majors> {
        let rest = body.strip_prefix(MAGIC)?;
        let ([lowest, highest, high, low], release) =
            rest.split_first_chunk::<4>().map(|(head, tail)| (*head, tail))?;
        let said = usize::from(u16::from_be_bytes([high, low]));
        if said != release.len() || said > MAX_RELEASE || lowest > highest {
            return None;
        }
        let release = String::from_utf8(release.to_vec()).ok()?;
        Some(Majors { lowest, highest, release })
    }
}

/// Why no majors answer was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotMajors {
    /// The stream ended, or failed, before it did.
    Cut,
    /// Its length says more than any majors answer is.
    TooLong,
    /// What came isn't one.
    Malformed,
}

impl std::fmt::Display for Majors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let here = Majors::spoken_here();
        write!(
            f,
            "it speaks protocol majors {} to {}; this machine speaks {} to {}",
            self.lowest, self.highest, here.lowest, here.highest
        )?;
        match self.to_update() {
            Some(ToUpdate::TheRelay) => f.write_str(": update the relay"),
            Some(ToUpdate::ThisMachine) => f.write_str(": update this machine"),
            None => Ok(()),
        }
    }
}

impl std::fmt::Display for NotMajors {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NotMajors::Cut => "it ended before saying which protocol majors it speaks",
            NotMajors::TooLong => "what it said of its protocol majors is longer than such an answer is",
            NotMajors::Malformed => "what it said of its protocol majors can't be read",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::golden::GoldenFolder;

    #[test]
    fn a_relays_answer_is_these_bytes_in_every_major() {
        let answer = Majors::spoken_here().encode().unwrap();
        assert_eq!(answer, b"\x00\x00\x00\x08YORI\x00\x01\x00\x00");
        GoldenFolder::of("0.2.0").check("majors.bin", &answer);
    }

    #[tokio::test]
    async fn an_answer_is_read_as_any_release_writes_it() {
        let newer = Majors { lowest: 2, highest: 3, release: "r".repeat(MAX_RELEASE) };
        let bytes = newer.encode().unwrap();
        assert_eq!(bytes.len(), 4 + MAX_LENGTH);
        assert_eq!(Majors::read(&mut &bytes[..]).await, Ok(newer.clone()));
        assert_eq!(newer.to_update(), Some(ToUpdate::ThisMachine));
        assert!(newer.to_string().ends_with(": update this machine"), "{newer}");
        let older = Majors { lowest: 0, highest: 0, release: String::new() };
        assert_eq!(older.to_update(), None, "legacy is spoken here");
        let too_long = Majors { release: "r".repeat(MAX_RELEASE + 1), ..newer };
        assert_eq!(too_long.encode(), None);
    }

    #[tokio::test]
    async fn what_isnt_an_answer_is_refused_without_reading_past_its_most() {
        let longer = (MAX_LENGTH as u32 + 1).to_be_bytes();
        assert_eq!(Majors::read(&mut &longer[..]).await, Err(NotMajors::TooLong));
        for body in [
            &b"YORZ\x00\x01\x00\x00"[..],
            b"YORI\x00\x01\x00\x01",
            b"YORI\x02\x01\x00\x00",
            b"YORI\x00\x01\x00\x01\xff",
        ] {
            let bytes = [&(body.len() as u32).to_be_bytes()[..], body].concat();
            assert_eq!(Majors::read(&mut &bytes[..]).await, Err(NotMajors::Malformed), "{body:?}");
        }
        assert_eq!(Majors::read(&mut &b"\x00\x00\x00\x08YORI"[..]).await, Err(NotMajors::Cut));
    }
}
