//! A place taken over from a new network, as the relay keeps it: a key with
//! every connection it may have still takes one over, and the place listens and
//! passes its dials from the connection that took it. (How a machine's end
//! takes a connection over is that crate's to test, and the rest of the relay's
//! rules for a take-over are in `src/server/serve/tests`.)

use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::server::Timers;
use yori_relay_protocol::frame::{FromRelay, Refused};
use yori_relay_protocol::key::Signer as _;

#[tokio::test]
async fn a_key_with_every_connection_it_may_have_still_takes_one_over() {
    let relay = TestRelay::with(Some("[key]\nconnections = 1\n"), Timers::default()).await;
    let key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &key).await;
    listener.listen().await.unwrap();
    let mut another = ByHand::unproved(&relay.at_over_udp()).await;
    another.say(another.proof(&key));
    assert_eq!(another.said().await, Some(FromRelay::Refused(Refused::TooManyConnections)));

    let mut taken = ByHand::taking_over(&relay.at_over_udp(), &key, &listener.secret.unwrap(), 1).await;
    taken.holds_its_secret().await;
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    dialer.dial(key.key());
    let (arrived, _) = taken.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    assert!(taken.send(arrived, b"taken over"));
    assert_eq!(dialer.packet().await, (dial, b"taken over".to_vec()));
}
