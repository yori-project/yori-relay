//! The request TLS over TCP starts with, as the relay reads it
//! ([`yori_relay_protocol::upgrade`]): `GET` of the relay's path, asking to
//! upgrade to the relay protocol in the majors its `Upgrade` lists. The
//! relay takes the newest it speaks among them, whatever their order; asked
//! for none it speaks, it answers `426`, listing those it does. Anything
//! else is answered as a web server answers what it doesn't serve, and the
//! connection is closed.

use yori_relay_protocol::major::{Major, SPOKEN};
use yori_relay_protocol::upgrade::answer::{TURNED_AWAY, TurnedAway, UNAVAILABLE, UPGRADE_REQUIRED};
use yori_relay_protocol::upgrade::{MAX_HEADERS, PATH, items, lists, names};

/// Why a request isn't taken, and so what the relay answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NotTaken {
    /// No HTTP request at all.
    BadRequest,
    /// A request for something the relay doesn't serve.
    NotFound,
    /// The relay's path, without asking to upgrade to its protocol in a
    /// major it speaks.
    UpgradeRequired,
    /// Any request, on a connection the relay turned away at one of its
    /// limits, and why.
    TurnedAway(TurnedAway),
}

impl NotTaken {
    /// The relay's whole answer: the connection is closed after it.
    pub fn answer(self) -> String {
        let (status, more) = match self {
            NotTaken::BadRequest => ("400 Bad Request".to_string(), String::new()),
            NotTaken::NotFound => ("404 Not Found".to_string(), String::new()),
            NotTaken::UpgradeRequired => {
                (format!("{UPGRADE_REQUIRED} Upgrade Required"), format!("Upgrade: {}\r\n", names(&SPOKEN)))
            }
            NotTaken::TurnedAway(why) => {
                (format!("{UNAVAILABLE} Service Unavailable"), format!("{TURNED_AWAY}: {}\r\n", why.token()))
            }
        };
        format!("HTTP/1.1 {status}\r\n{more}Content-Length: 0\r\nConnection: close\r\n\r\n")
    }
}

/// How far a request's head has come, for [`read_head`]: its length once
/// it is whole.
///
/// [`read_head`]: yori_relay_protocol::upgrade::head::read_head
pub(super) fn request_head(bytes: &[u8]) -> httparse::Result<usize> {
    httparse::Request::new(&mut [httparse::EMPTY_HEADER; MAX_HEADERS]).parse(bytes)
}

/// The major the relay takes the request in `head` in, if it takes it.
pub(super) fn read(head: &[u8]) -> Result<Major, NotTaken> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    match request.parse(head) {
        Ok(httparse::Status::Complete(_)) => {}
        _ => return Err(NotTaken::BadRequest),
    }
    if request.method != Some("GET") || request.path != Some(PATH) {
        return Err(NotTaken::NotFound);
    }
    let said = |name: &'static str| request.headers.iter().filter(move |header| header.name.eq_ignore_ascii_case(name));
    let upgrade = said("connection").any(|header| lists(header.value, "upgrade"));
    if request.version != Some(1) || !upgrade {
        return Err(NotTaken::UpgradeRequired);
    }
    let asked: Vec<Vec<u8>> = said("upgrade").flat_map(|header| items(header.value)).collect();
    newest_asked(&asked).ok_or(NotTaken::UpgradeRequired)
}

/// The newest major the relay speaks among those `asked` for by name.
fn newest_asked(asked: &[Vec<u8>]) -> Option<Major> {
    SPOKEN.into_iter().find(|major| asked.iter().any(|name| Major::named(name) == Some(*major)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use yori_relay_protocol::upgrade::request;

    use yori_relay_protocol::upgrade::answer::{NotSwitched, switched};

    fn with(headers: &str) -> String {
        format!(
            "GET /yori-relay HTTP/1.1\r\nHost: relay.example.org\r\nConnection: Upgrade\r\nUpgrade: yori-relay\r\n{headers}\r\n"
        )
    }

    #[test]
    fn a_machines_request_is_taken_in_the_newest_major_it_asked_for() {
        assert_eq!(read(request("relay.example.org", 443, &SPOKEN).as_bytes()), Ok(Major::One));
        assert_eq!(read(request("relay.example.org", 443, &[Major::Legacy]).as_bytes()), Ok(Major::Legacy));
        let mixed = "GET /yori-relay HTTP/1.1\r\nconnection: keep-alive, UPGRADE\r\nupgrade: Yori-Relay\r\n\r\n";
        assert_eq!(read(mixed.as_bytes()), Ok(Major::Legacy), "as 0.1.0's machines ask");
        let any_order = "GET /yori-relay HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: yori-relay, YORI-RELAY/1, yori-relay/9\r\n\r\n";
        assert_eq!(read(any_order.as_bytes()), Ok(Major::One), "the newest it speaks, whatever the order");
    }

    #[test]
    fn a_request_for_no_major_the_relay_speaks_is_told_those_it_does() {
        let newer = "GET /yori-relay HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: yori-relay/2\r\n\r\n";
        assert_eq!(read(newer.as_bytes()), Err(NotTaken::UpgradeRequired));
        let answer = NotTaken::UpgradeRequired.answer();
        assert!(answer.starts_with("HTTP/1.1 426 Upgrade Required\r\n"), "{answer}");
        assert!(answer.contains("\r\nUpgrade: yori-relay/1, yori-relay\r\n"), "{answer}");
        let Err(NotSwitched::NoMajorInCommon(majors)) = switched(answer.as_bytes(), &[]) else { panic!("{answer}") };
        assert_eq!((majors.lowest, majors.highest), (0, 1));
    }

    #[test]
    fn anything_else_is_answered_as_a_web_server_would() {
        for (head, not) in [
            ("GET / HTTP/1.1\r\nHost: relay.example.org\r\n\r\n", NotTaken::NotFound),
            ("POST /yori-relay HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: yori-relay\r\n\r\n", NotTaken::NotFound),
            ("GET /yori-relay HTTP/1.1\r\nHost: relay.example.org\r\n\r\n", NotTaken::UpgradeRequired),
            (
                "GET /yori-relay HTTP/1.1\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n",
                NotTaken::UpgradeRequired,
            ),
            ("GET /yori-relay HTTP/1.1\r\nUpgrade: yori-relay\r\n\r\n", NotTaken::UpgradeRequired),
            (
                "GET /yori-relay HTTP/1.0\r\nConnection: Upgrade\r\nUpgrade: yori-relay\r\n\r\n",
                NotTaken::UpgradeRequired,
            ),
            ("\x16\x03\x01\x02\x00\r\n\r\n", NotTaken::BadRequest),
            ("GET /yori-relay HTTP/1.1\r\nHost", NotTaken::BadRequest),
        ] {
            assert_eq!(read(head.as_bytes()), Err(not), "{head:?}");
        }
        let many: String = (0..=MAX_HEADERS).map(|i| format!("X-{i}: 1\r\n")).collect();
        assert_eq!(read(with(&many).as_bytes()), Err(NotTaken::BadRequest));
    }

    #[test]
    fn a_connection_turned_away_is_told_why_as_a_machine_reads_it() {
        for why in [TurnedAway::Busy, TurnedAway::TooFast] {
            let answer = NotTaken::TurnedAway(why).answer();
            assert_eq!(switched(answer.as_bytes(), &SPOKEN), Err(NotSwitched::TurnedAway(why)), "{answer}");
        }
    }
}
