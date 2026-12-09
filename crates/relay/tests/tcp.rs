//! Where UDP is blocked: the relay
//! takes TLS over TCP on the port number of its UDP, started as an HTTPS
//! request upgraded to the same frames under the same rules, and anything
//! else asked there is answered as a web server would. (How a machine
//! falls back to TCP is that crate's to test.)

use rustls::pki_types::ServerName;
use std::sync::Arc;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::WAIT;
use yori_relay_protocol::frame::{DialRefused, ListenRefused};
use yori_relay_protocol::handshake::check::{Check, tls};
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::major::{SPOKEN, quic_names};
use yori_relay_protocol::upgrade::MAX_HEAD;

#[tokio::test]
async fn one_port_serves_udp_and_tcp_and_the_rules_are_the_same_over_both() {
    let relay = TestRelay::start().await;
    assert_eq!(relay.relay.udp_addr(), relay.relay.tcp_addr(), "one port number for both");
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.listen().await.unwrap();

    // Both ends of a dial over TCP.
    let mut over_tcp = ByHand::proved(&relay.at_over_tcp(), &TestSigner::generate()).await;
    over_tcp.dial(listener_key.key());
    let (arrived, address) = listener.arrived().await;
    let dial = over_tcp.dialed().await.unwrap();
    assert_eq!(Some(address), over_tcp.address);
    assert!(listener.send(arrived, b"over tcp"));
    assert_eq!(over_tcp.packet().await, (dial, b"over tcp".to_vec()));
    listener.hang_up(arrived);
    assert_eq!(over_tcp.ended().await, dial);

    // One listener for a key, whatever each came over; a key nobody
    // listens for is as unreachable.
    let mut second = ByHand::proved(&relay.at_over_tcp(), &listener_key).await;
    assert_eq!(second.listen().await, Err(ListenRefused::AlreadyListening));
    second.dial(TestSigner::generate().key());
    assert_eq!(second.dialed().await, Err(DialRefused::NobodyListening));
    assert_eq!(relay.relay.counts().listening, 1);
}

/// What the relay at `relay`'s TCP port answers TLS offering `alpn` (or
/// none) and then `request`, which ends nothing it sends: its whole
/// answer, or nothing when it hung up.
async fn answer(relay: &TestRelay, alpn: Option<Vec<Vec<u8>>>, request: &str) -> String {
    let tls = tls(&Check::Pinned(relay.relay.pin()), alpn.unwrap_or_default()).unwrap();
    let stream = tokio::net::TcpStream::connect(relay.relay.tcp_addr()).await.unwrap();
    let name = ServerName::try_from("relay.invalid").unwrap();
    let connecting = tokio_rustls::TlsConnector::from(Arc::new(tls)).connect(name, stream);
    let Ok(mut stream) = tokio::time::timeout(WAIT, connecting).await.expect("the relay's TLS never came") else {
        return String::new();
    };
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(WAIT, stream.read_to_end(&mut answer)).await.expect("the relay never closed");
    String::from_utf8_lossy(&answer).into_owned()
}

#[tokio::test]
async fn a_request_for_majors_the_relay_doesnt_speak_is_told_those_it_does() {
    use yori_relay_protocol::upgrade::answer::{NotSwitched, switched};
    let relay = TestRelay::start().await;
    let http = Some(vec![yori_relay_protocol::upgrade::ALPN.to_vec()]);
    let newer =
        "GET /yori-relay HTTP/1.1\r\nHost: relay.invalid\r\nConnection: Upgrade\r\nUpgrade: yori-relay/2\r\n\r\n";
    let told = answer(&relay, http, newer).await;
    assert!(told.starts_with("HTTP/1.1 426 Upgrade Required\r\n"), "{told}");
    let Err(NotSwitched::NoMajorInCommon(majors)) = switched(told.as_bytes(), &[]) else { panic!("{told}") };
    assert_eq!((majors.lowest, majors.highest, majors.release.as_str()), (0, 1, ""));
    assert_eq!(relay.relay.counts().connections, 0);
}

#[tokio::test]
async fn anything_but_a_machines_request_over_tcp_is_answered_as_a_web_server_would() {
    let relay = TestRelay::start().await;
    let http = || Some(vec![yori_relay_protocol::upgrade::ALPN.to_vec()]);
    let page = answer(&relay, http(), "GET / HTTP/1.1\r\nHost: relay.invalid\r\n\r\n").await;
    assert!(page.starts_with("HTTP/1.1 404 Not Found\r\n"), "{page}");
    let plain = answer(&relay, http(), "GET /yori-relay HTTP/1.1\r\nHost: relay.invalid\r\n\r\n").await;
    assert!(plain.starts_with("HTTP/1.1 426 Upgrade Required\r\n"), "{plain}");
    assert!(plain.contains("\r\nUpgrade: yori-relay/1, yori-relay\r\n"), "the majors it speaks: {plain}");
    let junk = answer(&relay, http(), "\x00\x01\r\n\r\n").await;
    assert!(junk.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{junk}");
    // The relay protocol's own names are QUIC's alone: over TCP they are
    // hung up on, answering nothing.
    let quic_alpn = answer(
        &relay,
        Some(quic_names(&SPOKEN)),
        &yori_relay_protocol::upgrade::request("relay.invalid", 443, &SPOKEN),
    )
    .await;
    assert_eq!(quic_alpn, "");
    // No ALPN at all is HTTP's, as HTTP has it: answered too.
    let unnamed = answer(&relay, None, "GET / HTTP/1.1\r\nHost: relay.invalid\r\n\r\n").await;
    assert!(unnamed.starts_with("HTTP/1.1 404 Not Found\r\n"), "{unnamed}");
    // A head that starts with an empty line, which no machine sends, is
    // no request.
    let empty_first = answer(&relay, http(), "\r\nGET / HTTP/1.1\r\nHost: relay.invalid\r\n\r\n").await;
    assert!(empty_first.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{empty_first}");
    // What isn't HTTP is answered at once, though it never ends a line.
    let endless = answer(&relay, http(), "\x16\x03\x01 not a request").await;
    assert!(endless.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{endless}");
    // A head past its 8 KiB is refused, by a byte or by many.
    let request = |filler: usize| format!("GET /yori-relay HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(filler));
    let fits = MAX_HEAD - request(0).len();
    let just_past = answer(&relay, http(), &request(fits + 1)).await;
    assert!(just_past.starts_with("HTTP/1.1 400 Bad Request\r\n"), "{just_past}");
    let fitting = answer(&relay, http(), &request(fits)).await;
    assert!(fitting.starts_with("HTTP/1.1 426 Upgrade Required\r\n"), "{fitting}");
    // None of them proved anything.
    assert_eq!(relay.relay.counts().connections, 0);
}
