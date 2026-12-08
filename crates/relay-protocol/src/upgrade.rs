//! How TLS over TCP starts: as an
//! HTTPS request upgraded to the relay's frames (HTTP/1.1, RFC 9110,
//! 7.8), inside TLS that the relay ends: the session speaks HTTP's ALPN
//! and the machine's first words are an ordinary request, so a firewall
//! that doesn't decrypt sees ordinary HTTPS on 443. The relay answers
//! `101 Switching Protocols`, and frames follow at once both ways.
//!
//! What both ends need is here, with the machine's end of it: its
//! request, how a head is read ([`head`]), and the relay's answer and how
//! a machine reads it ([`answer`]). The relay's reading of a request is
//! the relay's own.

pub mod answer;
pub mod head;

/// The ALPN of TLS over TCP to a relay: HTTP/1.1's.
pub const ALPN: &[u8] = b"http/1.1";

/// The path a machine asks for.
pub const PATH: &str = "/yori-relay";

/// The protocol a machine asks to switch to, in `Upgrade`.
pub const PROTOCOL: &str = "yori-relay";

/// The most bytes of a request's or an answer's head (its lines and
/// headers): a machine's is about a hundred.
pub const MAX_HEAD: usize = 8 << 10;

/// The most headers a head may have.
pub const MAX_HEADERS: usize = 32;

/// The request a machine opens with, for the relay at `host` (as it
/// reached it: a name, or an address) and `port`.
pub fn request(host: &str, port: u16) -> String {
    // An IPv6 address in brackets, and the port when it isn't HTTPS's.
    let host = if host.contains(':') { format!("[{host}]") } else { host.to_string() };
    let host = if port == HTTPS_PORT { host } else { format!("{host}:{port}") };
    format!("GET {PATH} HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: {PROTOCOL}\r\n\r\n")
}

/// The port HTTPS is on unless a URL says another.
const HTTPS_PORT: u16 = 443;

/// Whether `value`, a header's comma-separated list, holds `token`
/// (HTTP's tokens are compared without case).
pub fn lists(value: &[u8], token: &str) -> bool {
    value.split(|byte| *byte == b',').any(|item| item.trim_ascii().eq_ignore_ascii_case(token.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_the_relay_as_it_was_reached() {
        assert!(request("relay.example.org", 443).contains("\r\nHost: relay.example.org\r\n"));
        assert!(request("relay.example.org", 8443).contains("\r\nHost: relay.example.org:8443\r\n"));
        assert!(request("2001:db8::7", 443).contains("\r\nHost: [2001:db8::7]\r\n"));
        assert!(request("2001:db8::7", 8443).contains("\r\nHost: [2001:db8::7]:8443\r\n"));
        let request = request("relay.example.org", 443);
        assert!(request.starts_with("GET /yori-relay HTTP/1.1\r\n") && request.ends_with("\r\n\r\n"), "{request}");
    }

    #[test]
    fn a_list_holds_a_token_whatever_its_case_and_spaces() {
        assert!(lists(b"keep-alive, Upgrade", "upgrade"));
        assert!(lists(b"yori-relay", PROTOCOL));
        assert!(!lists(b"yori-relayx, websocket", PROTOCOL));
        assert!(!lists(b"", PROTOCOL));
    }
}
