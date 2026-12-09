//! Protocol majors at the relay: each connection settles the newest major
//! both ends speak, over QUIC and over TCP alike; a machine that speaks none
//! the relay does is told which it does, before any proof; and machines of
//! different majors meet through one relay, dials and take-overs included,
//! each told everything in its own connection's major.

use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::WAIT;
use crate::by_hand::{At, ByHand};
use crate::server::Timers;
use yori_relay_protocol::frame::PLACE_DIALS;
use yori_relay_protocol::handshake::check::{self, Check};
use yori_relay_protocol::handshake::quic::{self, Accepting};
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::major::{Major, NO_MAJOR_IN_COMMON, SPOKEN};
use yori_relay_protocol::majors::Majors;

#[tokio::test]
async fn each_connection_settles_the_newest_major_both_ends_speak_over_udp_and_tcp() {
    let relay = TestRelay::with(None, Timers::default()).await;
    for at in [relay.at_over_udp(), relay.at_over_tcp()] {
        for (offers, settled) in
            [(&SPOKEN[..], Major::One), (&[Major::Legacy], Major::Legacy), (&[Major::One], Major::One)]
        {
            let connection = ByHand::proved(&at.clone().offering(offers), &TestSigner::generate()).await;
            assert_eq!(connection.major(), settled, "{offers:?}");
        }
    }
}

#[tokio::test]
async fn a_machine_that_speaks_no_major_the_relay_does_is_told_which_it_does_over_quic() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let offered = vec![b"yori-relay/2".to_vec(), NO_MAJOR_IN_COMMON.to_vec()];
    let tls = check::tls(&Check::Pinned(relay.relay.pin()), offered).unwrap();
    let endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let Ok(connection) = quic::connect(&endpoint, relay.relay.udp_addr(), "127.0.0.1", tls).await else {
        panic!("no QUIC connection to the relay")
    };
    let told = tokio::time::timeout(WAIT, quic::accept(&connection)).await.expect("the relay said nothing");
    let Err(Accepting::NoMajorInCommon(majors)) = told else { panic!("not told the relay's majors") };
    assert_eq!(majors, Majors { lowest: 0, highest: 1, release: String::new() }, "it names no release");
    tokio::time::timeout(WAIT, connection.closed()).await.expect("the connection was left open");
    assert_eq!(relay.relay.counts().connections, 0, "it proved nothing");
}

/// `key`'s listener at `at`, and a dial to it from `dialer_at`, packets
/// passed both ways.
async fn a_dial_between(at: &At, dialer_at: &At) {
    let key = TestSigner::generate();
    let mut listener = ByHand::proved(at, &key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(dialer_at, &TestSigner::generate()).await;
    dialer.dial(key.key());
    let (arrived, _) = listener.arrived().await;
    let dialed = dialer.dialed().await.unwrap();
    let between = format!("{:?} and {:?}", listener.major(), dialer.major());
    assert!(dialer.send(dialed, b"there"));
    assert_eq!(listener.packet().await, (arrived, b"there".to_vec()), "{between}");
    assert!(listener.send(arrived, b"back"));
    assert_eq!(dialer.packet().await, (dialed, b"back".to_vec()), "{between}");
    listener.hang_up(arrived);
    assert_eq!(dialer.ended().await, dialed, "{between}");
}

#[tokio::test]
async fn machines_of_different_majors_dial_each_other_through_one_relay() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let (legacy, one) = (&[Major::Legacy][..], &[Major::One][..]);
    for (listener, dialer) in [(legacy, one), (one, legacy)] {
        a_dial_between(&relay.at_over_udp().offering(listener), &relay.at_over_udp().offering(dialer)).await;
        a_dial_between(&relay.at_over_tcp().offering(listener), &relay.at_over_udp().offering(dialer)).await;
        a_dial_between(&relay.at_over_udp().offering(listener), &relay.at_over_tcp().offering(dialer)).await;
    }
}

#[tokio::test]
async fn a_place_is_taken_over_in_another_major_and_told_in_the_new_connections() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let (legacy, one) = (&[Major::Legacy][..], &[Major::One][..]);
    for (before, after) in [(legacy, one), (one, legacy)] {
        let key = TestSigner::generate();
        let mut old = ByHand::proved(&relay.at_over_udp().offering(before), &key).await;
        old.listen().await.unwrap();
        let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
        dialer.dial(key.key());
        let (dial, _) = old.arrived().await;
        let dialed = dialer.dialed().await.unwrap();

        let at = relay.at_over_udp().offering(after);
        let mut new = ByHand::taking_over(&at, &key, &old.secret.unwrap(), 1).await;
        assert_eq!(new.major(), after[0]);
        assert_eq!(old.said().await, None, "the old connection is hung up on");
        assert_eq!(new.place.len(), 1, "its dial, said in {after:?}: {:?}", new.place);
        assert!(dialer.send(dialed, b"to the new major"));
        assert_eq!(new.packet().await, (dial, b"to the new major".to_vec()));
    }
}

#[tokio::test]
async fn a_place_is_split_as_the_major_it_is_told_in_fits() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let mut holder = ByHand::proved(&relay.at_over_udp().offering(&[Major::Legacy]), &key).await;
    holder.listen().await.unwrap();
    let mut dialers = Vec::new();
    for _ in 0..=PLACE_DIALS {
        let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
        dialer.dial(key.key());
        holder.arrived().await;
        dialers.push(dialer);
    }

    // More dials than one legacy frame names: major 1 says them in one
    // frame, legacy in two.
    let one = ByHand::taking_over(&relay.at_over_udp().offering(&[Major::One]), &key, &holder.secret.unwrap(), 1).await;
    assert_eq!((one.place.len(), one.place_frames), (PLACE_DIALS + 1, 1), "in major 1");
    let legacy = relay.at_over_udp().offering(&[Major::Legacy]);
    let legacy = ByHand::taking_over(&legacy, &key, &one.secret.unwrap(), 2).await;
    assert_eq!((legacy.place.len(), legacy.place_frames), (PLACE_DIALS + 1, 2), "in legacy");
}
