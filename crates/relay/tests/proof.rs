//! A proof the relay doesn't take, as the relay says it:
//! a key with as many connections as it may is refused at its proof,
//! saying so, and the one that is there stays. What a connection can't
//! do without a proof, and proofs that are none, are in the crate's own
//! tests (`src/server/serve/tests`).

use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::server::Timers;
use yori_relay_protocol::frame::{FromRelay, Refused};
use yori_relay_protocol::key::Signer as _;

#[tokio::test]
async fn a_machine_whose_proof_the_relay_refuses_is_told_why() {
    let relay = TestRelay::with(Some("[key]\nconnections = 1\n"), Timers::default()).await;
    let key = TestSigner::generate();
    let mut first = ByHand::proved(&relay.at_over_udp(), &key).await;
    let mut again = ByHand::unproved(&relay.at_over_udp()).await;
    again.say(again.proof(&key));
    assert_eq!(again.said().await, Some(FromRelay::Refused(Refused::TooManyConnections)));
    // The one that is there is still there.
    first.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    dialer.dial(key.key());
    assert!(matches!(first.said().await, Some(FromRelay::Arrived { .. })));
}
