//! A unproved connection that is ended to make room for one
//! from a range with fewer unproved: closed at
//! once and counted, whether it is still to send its proof or has been
//! refused at it and is closing.

use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::{At, ByHand, Over};
use crate::server::Timers;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use yori_relay_protocol::frame::{FromRelay, Refused, ToRelay};
use yori_relay_protocol::key::Signer as _;

/// Two connections may wait at once, and holding both is a range's share
/// (two, the least a share is): any other range's arrival ends the older,
/// whatever its age.
const TWO_UNPROVED: &str = "[relay]\nunproved = 2\n";

/// Well under the second a relay waits for one it refused to hang up
/// (the link's own wait in closing): it must stay under that, or the test
/// passes on a relay that waits its whole time and can't fail.
const HUNG_UP_WITHIN: Duration = Duration::from_millis(500);

fn elsewhere() -> SocketAddr {
    "192.0.2.9:4433".parse().unwrap()
}

#[tokio::test]
async fn an_unproved_connection_ended_to_make_room_is_closed_at_once_and_counted() {
    let relay = TestRelay::with(Some(TWO_UNPROVED), Timers::default()).await;
    let mut older = ByHand::unproved(&relay.at_over_udp()).await;
    let mut younger = ByHand::unproved(&relay.at_over_udp()).await;
    let _newcomer = relay.relay.shared.arrive(elsewhere()).expect("no room was made");
    assert_eq!(older.said().await, None, "it was left open");
    let counts = relay.relay.counts();
    assert_eq!((counts.unproved_ended, counts.refused), (1, 1), "{counts:?}");
    // The younger is still there to prove its key.
    younger.say(younger.proof(&TestSigner::generate()));
    assert!(matches!(younger.said().await, Some(FromRelay::Proved { .. })));
}

#[tokio::test]
async fn one_refused_at_its_proof_and_closing_is_ended_at_once_to_make_room() {
    let relay = TestRelay::with(Some(TWO_UNPROVED), Timers::default()).await;
    let endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let on_endpoint = At { over: Over::UdpOn(endpoint.clone()), ..relay.at_over_udp() };
    let mut refused = ByHand::unproved(&on_endpoint).await;
    let _younger = ByHand::unproved(&relay.at_over_udp()).await;
    // A proof by one key signed by another: refused, and it says nothing
    // more, so the relay waits for it to hang up first.
    let mut proof = refused.proof(&TestSigner::generate());
    let ToRelay::Prove { key, .. } = &mut proof else { unreachable!() };
    *key = *TestSigner::generate().key().as_bytes();
    // From before the relay hears it: its wait for this machine to hang up
    // starts after.
    let refusing = Instant::now();
    refused.say(proof);
    assert_eq!(refused.said().await, Some(FromRelay::Refused(Refused::NotProved)));
    // It stays open, saying nothing: the relay would wait a second for it
    // to hang up. Ended to make room, the relay hangs up on it at once.
    let _newcomer = relay.relay.shared.arrive(elsewhere()).expect("no room was made");
    while endpoint.open_connections() > 0 {
        assert!(refusing.elapsed() < HUNG_UP_WITHIN, "still open after {:?}", refusing.elapsed());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let counts = relay.relay.counts();
    assert_eq!((counts.unproved_ended, counts.refused), (1, 1), "{counts:?}");
}
