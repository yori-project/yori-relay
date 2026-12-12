//! A connection's start and its silence: one time covers
//! the handshake and the proof, a connection that stalls anywhere before
//! it proved a key is given up, and so is one that proved a key and then
//! says nothing.

use crate::by_hand::ByHand;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::WAIT;
use crate::server::Timers;
use std::sync::Arc;
use std::time::Duration;
use yori_relay_protocol::frame::{FromRelay, MAX_PACKET, ToRelay};
use yori_relay_protocol::handshake::check::Check;
use yori_relay_protocol::major::{SPOKEN, quic_names};

fn quick_to_give_up() -> Timers {
    Timers { proved_within: Duration::from_millis(300), ..Timers::default() }
}

#[tokio::test]
async fn a_connection_that_proves_nothing_in_time_is_hung_up_on() {
    let relay = TestRelay::with(None, quick_to_give_up()).await;
    for at in [relay.at_over_udp(), relay.at_over_tcp()] {
        let mut idle = ByHand::unproved(&at).await;
        assert_eq!(idle.said().await, None);
    }
}

#[tokio::test]
async fn a_quic_connection_that_lets_no_stream_open_is_given_up_in_the_same_time() {
    let relay = TestRelay::with(None, quick_to_give_up()).await;
    // A machine's own TLS, with a transport that allows the relay no
    // stream: the relay can't even send its challenge.
    let tls =
        yori_relay_protocol::handshake::check::tls(&Check::Pinned(relay.relay.pin()), quic_names(&SPOKEN)).unwrap();
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap();
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    let mut transport = quinn::TransportConfig::default();
    transport.max_concurrent_bidi_streams(quinn::VarInt::from_u32(0));
    config.transport_config(Arc::new(transport));
    let endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let connection = endpoint.connect_with(config, relay.relay.udp_addr(), "relay.invalid").unwrap().await.unwrap();

    let ended = tokio::time::timeout(WAIT, connection.closed()).await;
    assert!(ended.is_ok(), "the relay kept a connection it could never challenge");
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.refused), (0, 1), "{counts:?}");
}

#[tokio::test]
async fn quic_speaks_the_relay_protocols_names_alone() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let connect = async |alpn: Vec<Vec<u8>>| {
        let tls = yori_relay_protocol::handshake::check::tls(&Check::Pinned(relay.relay.pin()), alpn).unwrap();
        let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap();
        let config = quinn::ClientConfig::new(Arc::new(crypto));
        let endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
        let connecting = endpoint.connect_with(config, relay.relay.udp_addr(), "relay.invalid").unwrap();
        tokio::time::timeout(WAIT, connecting).await.unwrap()
    };
    assert!(connect(quic_names(&SPOKEN)).await.is_ok());
    assert!(connect(vec![yori_relay_protocol::upgrade::ALPN.to_vec()]).await.is_err(), "QUIC took HTTP's ALPN");
}

#[tokio::test]
async fn a_listener_that_goes_silent_is_given_up_and_its_place_is_free() {
    let timers = Timers { silent_for: Duration::from_millis(300), ..Timers::default() };
    let relay = TestRelay::with(None, timers).await;
    let key = TestSigner::generate();
    // It says nothing more once it listens (a machine whose network went
    // away).
    let mut silent = ByHand::proved(&relay.at_over_udp(), &key).await;
    silent.say(ToRelay::Listen);
    assert_eq!(silent.said().await, Some(FromRelay::Listening));
    assert_eq!(silent.said().await, None, "the silent one was hung up on");

    let mut again = ByHand::proved(&relay.at_over_udp(), &key).await;
    assert_eq!(again.listen().await, Ok(()));
}

#[tokio::test]
async fn a_whole_packet_fits_one_datagram_once_the_path_is_known_to_carry_it() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let tls =
        yori_relay_protocol::handshake::check::tls(&Check::Pinned(relay.relay.pin()), quic_names(&SPOKEN)).unwrap();
    let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap();
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    config.transport_config(Arc::new(yori_relay_protocol::transport::transport(false).unwrap()));
    let endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let machine = endpoint.connect_with(config, relay.relay.udp_addr(), "relay.invalid").unwrap().await.unwrap();
    // The dial's four bytes and the packet.
    let needed = 4 + MAX_PACKET;
    let deadline = tokio::time::Instant::now() + WAIT;
    while machine.max_datagram_size().is_none_or(|room| room < needed) {
        assert!(tokio::time::Instant::now() < deadline, "a datagram carries {:?}", machine.max_datagram_size());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(machine.stats().path.cwnd >= 1 << 20, "cwnd was {}", machine.stats().path.cwnd);
}
