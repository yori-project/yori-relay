//! What a quiet place holds of the relay, and what ends it for room: its
//! holder's slot in the relay's admission is kept while it is quiet, so a relay
//! full of quiet places within their ranges' shares takes no more; a full relay
//! ends the place quiet longest of a range over its share, so a machine that
//! moved takes its own place over through a flood of them; and a new
//! connection of a key ends its key's quiet places only when that makes
//! room for it, its range asked first.

use crate::by_hand::ByHand;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::until;
use crate::server::Timers;
use crate::server::admission::Limit;
use futures_util::FutureExt as _;
use std::net::SocketAddr;
use std::time::{Duration, Instant};
use yori_relay_protocol::frame::{FromRelay, Refused};

/// `n` places of keys of their own, proved from loopback, each gone quiet
/// in turn: the secret of each.
async fn quiet_places(relay: &TestRelay, n: u64) -> Vec<yori_relay_protocol::take_over::Secret> {
    let mut secrets = Vec::new();
    for quiet in 1..=n {
        let place = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
        secrets.push(place.secret.unwrap());
        drop(place);
        until("the place goes quiet", || relay.relay.counts().quiet == quiet).await;
    }
    secrets
}

fn at(address: &str) -> SocketAddr {
    SocketAddr::new(address.parse().unwrap(), 4710)
}

#[tokio::test]
async fn a_relay_full_of_quiet_places_within_their_shares_turns_the_next_arrival_away() {
    // Three connections, a share of all three: loopback is at its share,
    // never over it.
    let limits = "[relay]\nconnections = 3\nfair_shares = 1\n";
    let relay = TestRelay::with(Some(limits), Timers::default()).await;
    quiet_places(&relay, 3).await;
    assert_eq!(relay.relay.counts().connections, 3);
    assert_eq!(relay.relay.shared.arrive(at("203.0.113.1")).err(), Some(Limit::Connections));
    assert_eq!(relay.relay.counts().quiet_ended, 0);
}

#[tokio::test]
async fn a_machine_that_moved_takes_its_place_over_through_a_flood_of_quiet_places() {
    // Three connections, nearly full only once full, a share of one.
    let limits = "[relay]\nconnections = 3\nfair_shares = 3\nnearly_full_percent = 100\n";
    let relay = TestRelay::with(Some(limits), Timers::default()).await;
    let key = TestSigner::generate();
    let place = ByHand::proved(&relay.at_over_udp(), &key).await;
    let secret = place.secret.unwrap();
    drop(place);
    until("the machine's place goes quiet", || relay.relay.counts().quiet == 1).await;
    // A flood from one address fills the relay with quiet places: two,
    // over its share.
    let relay_limits = *relay.relay.shared.limits.borrow();
    let mut flood = Vec::new();
    for _ in 0..2 {
        let (arriving, ended) = relay.relay.shared.arrive(at("198.51.100.7")).unwrap();
        assert_eq!(arriving.slot.prove(&relay_limits), crate::server::admission::Proof::Proved);
        arriving.slot.go_quiet(Instant::now());
        flood.push((arriving, ended));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    // The machine, back from elsewhere, takes its place over: the flood's
    // place quiet longest is ended for it, and the other kept.
    let _back = ByHand::taking_over(&relay.at_over_udp(), &key, &secret, 1).await;
    let ended: Vec<bool> = flood.iter_mut().map(|(_, ended)| ended.now_or_never().is_some()).collect();
    assert_eq!(ended, [true, false]);
    let counts = relay.relay.counts();
    assert_eq!((counts.quiet_ended, counts.taken_over, counts.quiet), (1, 1, 0), "{counts:?}");
}

#[tokio::test]
async fn a_new_connection_its_range_has_no_room_for_ends_none_of_its_keys_quiet_places() {
    let limits = "[key]\nconnections = 1\n[address]\nproved = 1\n";
    let relay = TestRelay::with(Some(limits), Timers::default()).await;
    let key = TestSigner::generate();
    drop(ByHand::proved(&relay.at_over_udp(), &key).await);
    until("the place goes quiet", || relay.relay.counts().quiet == 1).await;

    let mut another = ByHand::unproved(&relay.at_over_udp()).await;
    another.say(another.proof(&key));
    assert_eq!(another.said().await, Some(FromRelay::Refused(Refused::TooManyFromAddress)));
    let counts = relay.relay.counts();
    assert_eq!((counts.quiet, counts.quiet_ended_for_key), (1, 0), "{counts:?}");
}

#[tokio::test]
async fn past_a_lowered_key_count_a_new_connection_ends_none_of_its_keys_quiet_places() {
    let timers = Timers { reread_every: Duration::from_millis(50), ..Timers::default() };
    let relay = TestRelay::with(Some("[key]\nconnections = 2\n"), timers).await;
    let key = TestSigner::generate();
    let _there = ByHand::proved(&relay.at_over_udp(), &key).await;
    drop(ByHand::proved(&relay.at_over_udp(), &key).await);
    until("the place goes quiet", || relay.relay.counts().quiet == 1).await;
    // The key may have one now: ending its quiet place leaves it one, at
    // its count, so it is kept.
    std::fs::write(&relay.limits, "[key]\nconnections = 1\n").unwrap();
    until("the lower count is read", || relay.relay.limits().key.connections.is_some_and(|n| n.get() == 1)).await;

    let mut another = ByHand::unproved(&relay.at_over_udp()).await;
    another.say(another.proof(&key));
    assert_eq!(another.said().await, Some(FromRelay::Refused(Refused::TooManyConnections)));
    let counts = relay.relay.counts();
    assert_eq!((counts.quiet, counts.quiet_ended_for_key), (1, 0), "{counts:?}");
}
