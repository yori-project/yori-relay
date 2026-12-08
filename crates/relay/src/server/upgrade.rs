//! The request TLS over TCP starts with, as the relay reads it
//! ([`yori_relay_protocol::upgrade`]): `GET` of the relay's path, asking to
//! upgrade to the relay protocol. Anything else is answered as a web server
//! answers what it doesn't serve, and the connection is closed.

use yori_relay_protocol::upgrade::answer::{TURNED_AWAY, TurnedAway, UNAVAILABLE};
use yori_relay_protocol::upgrade::{MAX_HEADERS, PATH, PROTOCOL, lists};

/// Why a request isn't taken, and so what the relay answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NotTaken {
    /// No HTTP request at all.
    BadRequest,
    /// A request for something the relay doesn't serve.
    NotFound,
    /// The relay's path, without asking to upgrade to its protocol.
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
            NotTaken::UpgradeRequired => ("426 Upgrade Required".to_string(), format!("Upgrade: {PROTOCOL}\r\n")),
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

/// Whether the relay takes the request in `head`.
pub(super) fn read(head: &[u8]) -> Result<(), NotTaken> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut request = httparse::Request::new(&mut headers);
    match request.parse(head) {
        Ok(httparse::Status::Complete(_)) => {}
        _ => return Err(NotTaken::BadRequest),
    }
    if request.method != Some("GET") || request.path != Some(PATH) {
        return Err(NotTaken::NotFound);
    }
    let said = |name: &str, token: &str| {
        request.headers.iter().any(|header| header.name.eq_ignore_ascii_case(name) && lists(header.value, token))
    };
    if request.version != Some(1) || !said("connection", "upgrade") || !said("upgrade", PROTOCOL) {
        return Err(NotTaken::UpgradeRequired);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use yori_relay_protocol::upgrade::request;

    fn with(headers: &str) -> String {
        format!(
            "GET /yori-relay HTTP/1.1\r\nHost: relay.example.org\r\nConnection: Upgrade\r\nUpgrade: yori-relay\r\n{headers}\r\n"
        )
    }

    #[test]
    fn a_machines_request_is_taken() {
        assert_eq!(read(request("relay.example.org", 443).as_bytes()), Ok(()));
        let mixed = "GET /yori-relay HTTP/1.1\r\nconnection: keep-alive, UPGRADE\r\nupgrade: Yori-Relay\r\n\r\n";
        assert_eq!(read(mixed.as_bytes()), Ok(()));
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
        assert!(NotTaken::UpgradeRequired.answer().contains("\r\nUpgrade: yori-relay\r\n"));
    }

    #[test]
    fn a_connection_turned_away_is_told_why_as_a_machine_reads_it() {
        use yori_relay_protocol::upgrade::answer::{NotSwitched, switched};
        for why in [TurnedAway::Busy, TurnedAway::TooFast] {
            let answer = NotTaken::TurnedAway(why).answer();
            assert_eq!(switched(answer.as_bytes()), Err(NotSwitched::TurnedAway(why)), "{answer}");
        }
    }
}
