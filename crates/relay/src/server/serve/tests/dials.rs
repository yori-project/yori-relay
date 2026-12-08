//! Dials a listener doesn't answer: one the listener
//! never accepts is given up after its time, one the dialer gives up
//! first is taken back, and either way both ends are told and nothing
//! of it stays at the relay.

use crate::by_hand::ByHand;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::server::Timers;
use std::time::Duration;
use yori_relay_protocol::frame::{DialRefused, FromRelay, ToRelay};
use yori_relay_protocol::key::Signer as _;

#[tokio::test]
async fn a_dial_the_listener_never_accepts_is_given_up_and_both_are_told() {
    let timers = Timers { accepted_within: Duration::from_millis(300), ..Timers::default() };
    let relay = TestRelay::with(None, timers).await;
    let key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;

    // The listener hears of the dial and says nothing.
    dialer.dial(key.key());
    assert_eq!(dialer.dialed().await, Err(DialRefused::NoAnswer));
    let Some(FromRelay::Arrived { dial, .. }) = listener.said().await else { panic!("no dial arrived") };
    assert_eq!(listener.said().await, Some(FromRelay::Ended { dial }));
    assert_eq!(relay.relay.counts().dials, 0);

    // Nothing of it is left: the key is dialed again, and this time
    // accepted. An accepted dial is still there after the time an
    // unaccepted one is given (a quiet time that is itself the check).
    dialer.dial(key.key());
    listener.arrived().await;
    assert!(dialer.dialed().await.is_ok());
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(relay.relay.counts().dials, 1, "an accepted dial was given up");
}

#[tokio::test]
async fn a_dial_given_up_by_the_dialer_is_taken_back_at_the_relay() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;

    // The dialer stops waiting once the listener has heard of the dial.
    let ask = dialer.dial(key.key());
    let Some(FromRelay::Arrived { dial, .. }) = listener.said().await else { panic!("no dial arrived") };
    dialer.say(ToRelay::Cancel { ask });
    assert_eq!(listener.said().await, Some(FromRelay::Ended { dial }));
    assert_eq!(relay.relay.counts().dials, 0);
    // Accepting it now opens nothing, and the key can be dialed again.
    listener.say(ToRelay::Accept { dial });
    dialer.dial(key.key());
    listener.arrived().await;
    assert!(dialer.dialed().await.is_ok());
    assert_eq!(relay.relay.counts().dials, 1);
}
