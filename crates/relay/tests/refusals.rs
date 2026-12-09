//! How a relay tells a connection over TCP that it turned it away: telling is a
//! TLS handshake and an answer, so one address is told only two at once, each
//! within a few seconds, and past that its connections are closed without a
//! word; and addresses that hold their refusals open, however many, never keep
//! an address told fewer from being told.

use rustls::pki_types::ServerName;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpSocket, TcpStream};
use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::{WAIT, eventually};
use yori_relay::server::Timers;
use yori_relay_protocol::handshake::check::{self, Check};
use yori_relay_protocol::major::SPOKEN;
use yori_relay_protocol::upgrade;
use yori_relay_protocol::upgrade::answer::{self, TURNED_AWAY};

/// A TCP connection to `relay` from `from`, a loopback address.
async fn from(from: &str, relay: SocketAddr) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    let local: IpAddr = from.parse().unwrap();
    socket.bind(SocketAddr::new(local, 0)).unwrap_or_else(|e| panic!("no address {from} on loopback here: {e}"));
    socket.connect(relay).await.unwrap()
}

/// How long until `stream` is closed by the relay, waiting at most
/// `within`: `None` while it is still open then.
async fn closed_within(stream: &mut TcpStream, within: Duration) -> Option<Duration> {
    let started = Instant::now();
    let mut byte = [0u8; 1];
    let read = tokio::time::timeout(within, stream.read(&mut byte)).await;
    read.ok().map(|_| started.elapsed())
}

/// TLS to `relay` on `stream`, as a machine speaks it over TCP.
async fn tls(relay: &TestRelay, stream: TcpStream) -> tokio_rustls::client::TlsStream<TcpStream> {
    let tls = check::tls(&Check::Pinned(relay.relay.pin()), vec![upgrade::ALPN.to_vec()]).unwrap();
    let name = ServerName::try_from("relay.invalid").unwrap();
    tokio_rustls::TlsConnector::from(Arc::new(tls)).connect(name, stream).await.unwrap()
}

/// What the relay answers a machine's request over TLS on `stream`.
async fn told(relay: &TestRelay, stream: TcpStream) -> String {
    let mut stream = tls(relay, stream).await;
    stream.write_all(upgrade::request("relay.invalid", 443, &SPOKEN).as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(WAIT, stream.read_to_end(&mut answer)).await.expect("the relay never closed");
    String::from_utf8_lossy(&answer).into_owned()
}

#[tokio::test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs all of 127/8 on loopback, which only Linux answers on")]
async fn one_address_is_told_two_refusals_at_once_each_briefly_and_never_silences_another() {
    // The relay is full, so every new connection is turned away, and one
    // turned away has a second to be told.
    let timers = Timers { refused_within: Duration::from_secs(1), ..Timers::default() };
    assert!(2 * timers.refused_within < timers.proved_within);
    let relay = TestRelay::with(Some("[relay]\nconnections = 1\n"), timers).await;
    let _only = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    let at = relay.relay.tcp_addr();

    // Two from one address that never start their TLS are each held to be
    // told; a third is closed at once.
    let mut stalling = [from("127.0.0.1", at).await, from("127.0.0.1", at).await];
    let mut third = from("127.0.0.1", at).await;
    let third_closed = closed_within(&mut third, Duration::from_secs(1)).await;
    assert!(third_closed.is_some(), "a third refusal from one address was held to be told");

    // Another address is told why, meanwhile.
    let answer = told(&relay, from("127.0.0.2", at).await).await;
    assert!(answer.starts_with("HTTP/1.1 503 Service Unavailable\r\n"), "{answer}");
    assert!(answer.contains(&format!("\r\n{TURNED_AWAY}: busy\r\n")), "{answer}");

    // The two that said nothing are closed once their time is up, long
    // before a connection that is taken would be given up.
    for stalled in &mut stalling {
        let closed = closed_within(stalled, 2 * timers.refused_within).await;
        assert!(closed.is_some(), "a refusal that said nothing was held past {:?}", 2 * timers.refused_within);
    }
    // Then the address is told again.
    let again = told(&relay, from("127.0.0.1", at).await).await;
    assert!(again.contains(&format!("\r\n{TURNED_AWAY}: busy\r\n")), "{again}");
}

#[tokio::test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs all of 127/8 on loopback, which only Linux answers on")]
async fn many_addresses_holding_refusals_open_never_keep_another_from_being_told() {
    // The relay is full, and tells eight at once. Twenty addresses each
    // hold two refusals open without starting their TLS: five times what
    // the pool holds.
    let relay = TestRelay::with(Some("[relay]\nconnections = 1\ntelling = 8\n"), Timers::default()).await;
    let _only = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    let at = relay.relay.tcp_addr();
    let mut holding = Vec::new();
    for host in 10..30 {
        for _ in 0..2 {
            holding.push(from(&format!("127.0.0.{host}"), at).await);
        }
    }
    // An address that holds none is told why at once.
    let answer = tokio::time::timeout(WAIT, told(&relay, from("127.0.0.200", at).await)).await.expect("never told");
    assert!(answer.contains(&format!("\r\n{TURNED_AWAY}: busy\r\n")), "{answer}");
}

#[tokio::test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs all of 127/8 on loopback, which only Linux answers on")]
async fn with_no_room_to_tell_one_that_can_be_taken_is_taken_and_no_refusal_is_ended_for_it() {
    // Two places, both taken (from one address: no share kept short of
    // full), and one refusal told at once.
    let limits = "[relay]\nconnections = 2\ntelling = 1\nnearly_full_percent = 100\n";
    // The refusal held lives as long as the test needs it, however
    // slowly the test machine does what comes first.
    let timers = Timers { refused_within: 4 * WAIT, ..Timers::default() };
    let relay = TestRelay::with(Some(limits), timers).await;
    let first = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    let second = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    let at = relay.relay.tcp_addr();
    // Turned away while the relay is full, and told: it holds the one
    // place among those told, saying nothing yet.
    let held = from("127.0.0.1", at).await;
    // Each gives its place up: one left quiet would keep its slot.
    let free_a_place = async |machine: ByHand, left: u64| {
        machine.leave().await;
        let freed = eventually(async || Some(()).filter(|()| relay.relay.counts().connections == left).ok_or(()));
        freed.await.unwrap();
    };
    // From the same range there is no room to tell it, but it can be
    // taken: it is.
    free_a_place(first, 1).await;
    let taken = ByHand::proved(&relay.at_over_tcp(), &TestSigner::generate()).await;
    // From another range there would be room, by ending the refusal held;
    // but it is taken, so that refusal goes on.
    free_a_place(second, 1).await;
    let mut newcomer = tls(&relay, from("127.0.0.2", at).await).await;
    newcomer.write_all(upgrade::request("relay.invalid", 443, &SPOKEN).as_bytes()).await.unwrap();
    let answer = tokio::time::timeout(WAIT, answer::read_answer(&mut newcomer)).await.unwrap().unwrap();
    assert!(answer.head.starts_with(b"HTTP/1.1 101 "), "{}", String::from_utf8_lossy(&answer.head));
    let refused = told(&relay, held).await;
    assert!(refused.contains(&format!("\r\n{TURNED_AWAY}: busy\r\n")), "{refused}");
    drop(taken);
}
