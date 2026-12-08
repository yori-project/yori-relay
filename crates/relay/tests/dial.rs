//! Dialing a key through a relay: packets pass
//! between a dialer and the one listener for the key it dialed, each
//! connection gets only what was dialed to it or the answers to its own
//! dials, and each end is told what the relay sees of the other's and
//! its own address.

use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::eventually;
use yori_relay_protocol::frame::{DialId, DialRefused, MAX_PACKET};
use yori_relay_protocol::key::Signer as _;

#[tokio::test]
async fn packets_pass_both_ways_between_a_dialer_and_the_listener_for_the_key() {
    let relay = TestRelay::start().await;
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    dialer.dial(listener_key.key());

    // The listener is told where the relay saw the dialer, which
    // is what the relay tells the dialer it sees it at.
    let (arrived, from) = listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    assert_eq!(Some(from), dialer.address);
    assert!(from.ip().is_loopback() && from.port() != 0, "{from}");
    assert_ne!(Some(from), listener.address, "each end has its own");

    // Whole packets, as they are, both ways.
    let whole: Vec<u8> = (0..MAX_PACKET).map(|i| i as u8).collect();
    assert!(dialer.send(dial, &whole));
    assert_eq!(listener.packet().await, (arrived, whole.clone()));
    assert!(listener.send(arrived, b"back"));
    assert_eq!(dialer.packet().await, (dial, b"back".to_vec()));
    assert!(!dialer.send(dial, &[0; MAX_PACKET + 1]), "more than a packet is never sent");

    let counts = relay.relay.counts();
    assert_eq!((counts.packets, counts.bytes, counts.dials), (2, MAX_PACKET as u64 + 4, 1), "{counts:?}");
}

#[tokio::test]
async fn each_connection_gets_only_the_answers_to_its_own_dials() {
    let relay = TestRelay::start().await;
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.listen().await.unwrap();
    // Three connections of one key (an app, a command line and one more
    // of the same home), and a machine with another.
    let home = TestSigner::generate();
    let mut app = ByHand::proved(&relay.at_over_udp(), &home).await;
    let mut cli = ByHand::proved(&relay.at_over_udp(), &home).await;
    let mut idle = ByHand::proved(&relay.at_over_udp(), &home).await;
    let mut other = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;

    app.dial(listener_key.key());
    let (to_app, _) = listener.arrived().await;
    let app_dial = app.dialed().await.unwrap();
    cli.dial(listener_key.key());
    let (to_cli, _) = listener.arrived().await;
    let cli_dial = cli.dialed().await.unwrap();
    assert_ne!(to_app, to_cli);

    assert!(listener.send(to_app, b"for the app"));
    assert!(listener.send(to_cli, b"for the command line"));
    assert_eq!(app.packet().await, (app_dial, b"for the app".to_vec()));
    assert_eq!(cli.packet().await, (cli_dial, b"for the command line".to_vec()));

    // The same key got the idle connection nothing, and another machine
    // sending on the numbers of dials that aren't its own reaches nobody.
    for dial in [app_dial, cli_dial, to_app, to_cli] {
        other.send(dial, b"not mine");
        idle.send(dial, b"not mine");
    }
    eventually(async || Some(relay.relay.counts().dropped).filter(|dropped| *dropped == 8).ok_or(())).await.unwrap();
    // What each hears next is what was sent after, on its own dial.
    assert!(listener.send(to_app, b"app again"));
    assert_eq!(app.packet().await, (app_dial, b"app again".to_vec()));
    assert!(app.send(app_dial, b"from the app"));
    assert_eq!(listener.packet().await, (to_app, b"from the app".to_vec()));
    for quiet in [&mut idle, &mut other] {
        quiet.dial(listener_key.key());
        let (to_it, _) = listener.arrived().await;
        let own = quiet.dialed().await.unwrap();
        assert!(listener.send(to_it, b"now yours"));
        assert_eq!(quiet.packet().await, (own, b"now yours".to_vec()));
    }
}

#[tokio::test]
async fn a_dial_to_a_key_nobody_listens_for_is_refused() {
    let relay = TestRelay::start().await;
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    let connected_key = TestSigner::generate();
    let mut connected = ByHand::proved(&relay.at_over_udp(), &connected_key).await;
    // Connected isn't listening.
    for key in [connected_key.key(), TestSigner::generate().key()] {
        dialer.dial(key);
        assert_eq!(dialer.dialed().await, Err(DialRefused::NobodyListening));
    }
    connected.listen().await.unwrap();
    dialer.dial(connected_key.key());
    connected.arrived().await;
    dialer.dialed().await.unwrap();
    dialer.dial(connected_key.key());
    assert_eq!(dialer.dialed().await, Err(DialRefused::AlreadyDialed));
    assert_eq!(relay.relay.counts().dials, 1);
}

#[tokio::test]
async fn a_dial_is_over_for_both_ends_when_one_hangs_up_or_goes() {
    let relay = TestRelay::start().await;
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;

    // The dialer hangs up: the listener is told, and the number is dead.
    dialer.dial(listener_key.key());
    let (arrived, _) = listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    dialer.hang_up(dial);
    assert_eq!(listener.ended().await, arrived);

    // The listener hangs up: the dialer is told.
    dialer.dial(listener_key.key());
    let (arrived, _) = listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    listener.hang_up(arrived);
    assert_eq!(dialer.ended().await, dial);

    // The listener goes: the dialer is told, and its packets go nowhere.
    dialer.dial(listener_key.key());
    listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    listener.leave().await;
    assert_eq!(dialer.ended().await, dial);
    let before = relay.relay.counts();
    assert_eq!((before.listening, before.dials), (0, 0), "{before:?}");
    dialer.send(dial, b"anyone?");
    let dropped = eventually(async || Some(relay.relay.counts().dropped).filter(|d| *d > before.dropped).ok_or(()));
    dropped.await.unwrap();
    dialer.dial(TestSigner::generate().key());
    assert_eq!(dialer.dialed().await, Err(DialRefused::NobodyListening), "the connection itself carries on");
}

#[tokio::test]
async fn a_listener_may_only_accept_and_send_on_dials_made_to_it() {
    let relay = TestRelay::start().await;
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    dialer.dial(listener_key.key());
    let (arrived, _) = listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    // A number nobody gave it.
    let made_up = DialId(arrived.0 + 1000);
    listener.send(made_up, b"to nobody");
    listener.hang_up(made_up);
    assert!(listener.send(arrived, b"to the dialer"));
    assert_eq!(dialer.packet().await, (dial, b"to the dialer".to_vec()));
    assert_eq!(relay.relay.counts().dropped, 1);
}

#[tokio::test]
async fn a_connection_makes_only_so_many_dials_at_once() {
    let relay = TestRelay::start().await;
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    // Dials to keys nobody listens for, one after another: after the
    // first sixteen (and what a busy test machine's pauses let through)
    // the relay stops looking the key up at all.
    let mut made = 0;
    let refused = loop {
        dialer.dial(TestSigner::generate().key());
        match dialer.dialed().await {
            Err(DialRefused::NobodyListening) if made < 200 => made += 1,
            other => break other,
        }
    };
    assert_eq!(refused, Err(DialRefused::TooManyDials), "after {made} dials");
    assert!(made >= 16, "only {made} dials were let through");
}
