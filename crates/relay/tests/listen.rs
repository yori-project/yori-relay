//! Listening for a key: one connection at a time, a
//! second refused while the first lives, and the place free again once
//! it is gone.

use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::eventually;
use yori_relay_protocol::frame::ListenRefused;
use yori_relay_protocol::key::Signer as _;

#[tokio::test]
async fn a_second_listener_for_a_key_is_refused_while_the_first_lives() {
    let relay = TestRelay::start().await;
    let key = TestSigner::generate();
    let mut first = ByHand::proved(&relay.at_over_udp(), &key).await;
    first.listen().await.unwrap();
    let mut second = ByHand::proved(&relay.at_over_udp(), &key).await;
    assert_eq!(second.listen().await, Err(ListenRefused::AlreadyListening));
    assert_eq!(relay.relay.counts().listening, 1);

    // Being refused moved nothing: dials still reach the first, and the
    // second, still connected, may dial.
    second.dial(key.key());
    let (arrived, _) = first.arrived().await;
    let dial = second.dialed().await.unwrap();
    assert!(second.send(dial, b"to the first"));
    assert_eq!(first.packet().await, (arrived, b"to the first".to_vec()));

    // Another key's place is its own.
    let mut other = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    other.listen().await.unwrap();

    // Once the first is gone the second may listen. (Its dial is over
    // first, so all it hears next is about listening.)
    second.hang_up(dial);
    assert_eq!(first.ended().await, arrived);
    drop(first);
    let listening = eventually(async || second.listen().await).await;
    assert_eq!(listening, Ok(()));
}
