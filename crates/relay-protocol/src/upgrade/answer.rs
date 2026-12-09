//! A relay's answer to a machine's request: `101` switching to the relay
//! protocol in a major, `426` when the two speak no major in common, or
//! `503` turning the connection away at one of its limits, saying why in a
//! header of the relay's own; and how a machine reads it.

use super::head::{Head, NoHead, read_head};
use super::{MAX_HEADERS, items};
use crate::major::{Major, number_named};
use crate::majors::Majors;
use tokio::io::AsyncRead;

/// The status of a relay's answer to a request on a connection it turned
/// away at one of its limits: `503 Service Unavailable`, with
/// [`TURNED_AWAY`] saying why.
pub const UNAVAILABLE: u16 = 503;

/// The header of the relay's own that says why it turned a connection
/// away. A `503` without it isn't the relay's: anything on the way may
/// answer one.
pub const TURNED_AWAY: &str = "Yori-Relay-Turned-Away";

/// Why a relay turned a connection away, as its answer says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnedAway {
    /// It has as many connections as it takes, or as many unproved (that
    /// haven't proved a key yet) as it takes, from everyone or from the
    /// machine's address.
    Busy,
    /// Connections from the machine's address come faster than it takes
    /// them.
    TooFast,
    /// It is nearly full, and the machine's address (or a range it is in)
    /// already holds its fair share of it.
    NearlyFull,
}

impl TurnedAway {
    const ALL: [TurnedAway; 3] = [TurnedAway::Busy, TurnedAway::TooFast, TurnedAway::NearlyFull];

    /// How [`TURNED_AWAY`] says it.
    pub fn token(self) -> &'static str {
        match self {
            TurnedAway::Busy => "busy",
            TurnedAway::TooFast => "too-fast",
            TurnedAway::NearlyFull => "nearly-full",
        }
    }

    /// What [`TURNED_AWAY`]'s `value` says, if it is a reason a relay
    /// gives.
    fn of(value: &[u8]) -> Option<TurnedAway> {
        TurnedAway::ALL.into_iter().find(|why| value.trim_ascii().eq_ignore_ascii_case(why.token().as_bytes()))
    }
}

impl std::fmt::Display for TurnedAway {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            TurnedAway::Busy => "it is taking no more connections now",
            TurnedAway::TooFast => {
                "it takes no more new connections from this address for now: they come faster than it allows"
            }
            TurnedAway::NearlyFull => "it is nearly full, and this address already holds its share of it",
        })
    }
}

/// The status of a relay's answer to a request that asked for no major
/// it speaks: `426 Upgrade Required`, its `Upgrade` listing those it does.
pub const UPGRADE_REQUIRED: u16 = 426;

/// The relay's answer when it takes a request in `major`: that major's
/// frames follow it.
pub fn switching(major: Major) -> String {
    format!("HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: {}\r\n\r\n", major.name())
}

/// Read a relay's answer's head ([`read_head`]).
pub async fn read_answer(read: &mut (impl AsyncRead + Unpin)) -> Result<Head, NoHead> {
    read_head(read, answer_head).await
}

/// How far an answer's head has come, for [`read_head`].
fn answer_head(bytes: &[u8]) -> httparse::Result<usize> {
    httparse::Response::new(&mut [httparse::EMPTY_HEADER; MAX_HEADERS]).parse(bytes)
}

/// Why a relay's answer didn't switch to the relay protocol.
#[derive(Debug, PartialEq, Eq)]
pub enum NotSwitched {
    /// It turned the connection away at one of its limits, and why.
    TurnedAway(TurnedAway),
    /// It speaks no major this machine asked for: those it listed.
    NoMajorInCommon(Majors),
    /// Anything else: no relay, said with what it answered.
    Other(String),
}

impl std::fmt::Display for NotSwitched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotSwitched::TurnedAway(why) => write!(f, "it answered HTTP {UNAVAILABLE}: {why}"),
            NotSwitched::NoMajorInCommon(majors) => write!(f, "it answered HTTP {UPGRADE_REQUIRED}: {majors}"),
            NotSwitched::Other(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for NotSwitched {}

/// The major a relay's answer switched to: `101` naming exactly one of the
/// majors this machine `offered`. [`UNAVAILABLE`] with [`TURNED_AWAY`] is
/// the relay turning it away at a limit; [`UPGRADE_REQUIRED`] listing
/// majors by their names is the relay speaking none of those offered;
/// anything else, a `503` without that header too, is no relay, said with
/// its status.
pub fn switched(head: &[u8], offered: &[Major]) -> Result<Major, NotSwitched> {
    let other = |why: &str| Err(NotSwitched::Other(why.to_string()));
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut answer = httparse::Response::new(&mut headers);
    let Ok(httparse::Status::Complete(_)) = answer.parse(head) else { return other("its answer isn't HTTP") };
    let Some(code) = answer.code else { return other("its answer has no status") };
    let said = |name: &'static str| answer.headers.iter().filter(move |h| h.name.eq_ignore_ascii_case(name));
    if code == UNAVAILABLE
        && let Some(why) = said(TURNED_AWAY).find_map(|h| TurnedAway::of(h.value))
    {
        return Err(NotSwitched::TurnedAway(why));
    }
    let upgrades: Vec<Vec<u8>> = said("upgrade").flat_map(|h| items(h.value)).collect();
    if code == UPGRADE_REQUIRED
        && let Some(majors) = listed(&upgrades)
    {
        return Err(NotSwitched::NoMajorInCommon(majors));
    }
    if code != 101 {
        return other(&format!("it answered HTTP {code}, not the relay protocol"));
    }
    match upgrades.as_slice() {
        [only] => offered.iter().copied().find(|major| major.name().as_bytes() == only.as_slice()),
        _ => None,
    }
    .map_or_else(|| other("it switched to something other than the relay protocol"), Ok)
}

/// The majors `upgrades` name (`yori-relay` is 0, `yori-relay/<n>` is n),
/// any other token left out; `None` when they name none.
fn listed(upgrades: &[Vec<u8>]) -> Option<Majors> {
    let numbers: Vec<u8> = upgrades.iter().filter_map(|token| number_named(token)).collect();
    let (lowest, highest) = (numbers.iter().min()?, numbers.iter().max()?);
    Some(Majors { lowest: *lowest, highest: *highest, release: String::new() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::major::SPOKEN;

    #[tokio::test]
    async fn an_answer_is_read_to_its_end_and_what_follows_is_kept() {
        let mut stream: &[u8] = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: yori-relay\r\n\r\n\x00\x00\x00\x05frame";
        let Head { head, after } = read_answer(&mut stream).await.unwrap();
        assert!(head.ends_with(b"yori-relay\r\n\r\n"));
        assert_eq!(after, b"\x00\x00\x00\x05frame");
        assert_eq!(switched(&head, &SPOKEN), Ok(Major::Legacy));
    }

    #[test]
    fn only_a_switch_to_one_major_asked_for_is_taken() {
        for major in SPOKEN {
            assert_eq!(switched(switching(major).as_bytes(), &SPOKEN), Ok(major));
        }
        assert_eq!(
            switched(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: Yori-Relay/1\r\n\r\n", &SPOKEN),
            Ok(Major::One)
        );
        for (answer, said) in [
            (&b"HTTP/1.1 404 Not Found\r\n\r\n"[..], "HTTP 404"),
            (b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n", "something other"),
            (b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: yori-relay/1, yori-relay\r\n\r\n", "something other"),
            (b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: yori-relay/2\r\n\r\n", "something other"),
            (b"HTTP/1.1 101 Switching Protocols\r\n\r\n", "something other"),
            (b"SSH-2.0-OpenSSH\r\n\r\n", "isn't HTTP"),
        ] {
            let why = switched(answer, &SPOKEN).unwrap_err().to_string();
            assert!(why.contains(said), "{why}");
        }
        let legacy_only = switched(switching(Major::One).as_bytes(), &[Major::Legacy]).unwrap_err().to_string();
        assert!(legacy_only.contains("something other"), "a major it didn't ask for: {legacy_only}");
    }

    #[test]
    fn a_426_listing_majors_is_the_relay_speaking_none_asked_for() {
        let newer = b"HTTP/1.1 426 Upgrade Required\r\nUpgrade: yori-relay/3, yori-relay/2, websocket\r\n\r\n";
        let Err(NotSwitched::NoMajorInCommon(majors)) = switched(newer, &SPOKEN) else { panic!("not read as majors") };
        assert_eq!((majors.lowest, majors.highest), (2, 3));
        assert!(majors.to_string().ends_with(": update this machine"), "{majors}");
        // A relay that speaks only legacy, met by a machine that no longer
        // does.
        let legacy_only = b"HTTP/1.1 426 Upgrade Required\r\nUpgrade: yori-relay\r\n\r\n";
        let Err(NotSwitched::NoMajorInCommon(majors)) = switched(legacy_only, &[Major::One]) else { panic!() };
        assert_eq!((majors.lowest, majors.highest), (0, 0));
        // Anyone else's 426.
        let other = b"HTTP/1.1 426 Upgrade Required\r\nUpgrade: TLS/1.3\r\n\r\n";
        assert!(matches!(switched(other, &SPOKEN), Err(NotSwitched::Other(_))));
    }

    #[test]
    fn only_a_503_that_says_it_is_the_relays_is_a_relay_turning_a_connection_away() {
        for why in TurnedAway::ALL {
            let answer = format!("HTTP/1.1 503 Service Unavailable\r\n{TURNED_AWAY}: {}\r\n\r\n", why.token());
            assert_eq!(switched(answer.as_bytes(), &SPOKEN), Err(NotSwitched::TurnedAway(why)));
        }
        let mixed = b"HTTP/1.1 503 Service Unavailable\r\nyori-relay-turned-away: Too-Fast\r\n\r\n";
        assert_eq!(switched(mixed, &SPOKEN), Err(NotSwitched::TurnedAway(TurnedAway::TooFast)));
        // Anyone else's 503, as a box on the way answers, or one with a
        // reason no relay gives.
        for answer in [
            &b"HTTP/1.1 503 Service Unavailable\r\n\r\n"[..],
            b"HTTP/1.1 503 Service Unavailable\r\nUpgrade: yori-relay\r\n\r\n",
            b"HTTP/1.1 503 Service Unavailable\r\nYori-Relay-Turned-Away: closed\r\n\r\n",
            b"HTTP/1.1 429 Too Many Requests\r\nYori-Relay-Turned-Away: busy\r\n\r\n",
        ] {
            let Err(NotSwitched::Other(why)) = switched(answer, &SPOKEN) else { panic!("{answer:?} was the relay's") };
            assert!(why.starts_with("it answered HTTP "), "{why}");
        }
    }
}
