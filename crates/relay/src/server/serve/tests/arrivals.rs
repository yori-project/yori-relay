//! Who a relay lets arrive, asked of it
//! directly for addresses no loopback has, IPv6 ranges among them: a few
//! addresses, or one /56 using many of its /64s, take no more than their
//! share once the relay is nearly full, so a newcomer still gets in and
//! nothing already there is cut; and the relay's own handshake rate turns
//! the next away, never used up by a range past its own.

use crate::by_hand::test_relay::TestRelay;
use crate::server::admission::{Ended, Limit, Proof};
use crate::server::{Relay, Timers, serve::Arriving};
use futures_util::FutureExt as _;
use std::net::SocketAddr;

/// Room for every handshake the tests make, so only what each tests
/// turns anyone away.
const FAST: &str = "handshakes_per_second = 100000\nhandshake_burst = 100000\n";

/// A relay of 64 places (nearly full at 48, a share of 4) with `more` in
/// its limits file. Its addresses may have all of them unproved, and so
/// may it.
async fn of_64_places(more: &str) -> TestRelay {
    let limits = format!(
        "[relay]\nconnections = 64\n{FAST}[address]\nunproved = 64\n{FAST}[ipv6_56]\nunproved = 1000\n{FAST}\
         [ipv6_48]\nunproved = 1000\n{FAST}{more}"
    );
    TestRelay::with(Some(&limits), Timers::default()).await
}

/// Arrive from each of `from` in turn until one is turned away: those let
/// in, each with what resolves if it is ended to make room, and the limit
/// that turned the next away.
fn until_turned_away(
    relay: &Relay,
    from: impl IntoIterator<Item = SocketAddr>,
) -> (Vec<(Arriving, Ended)>, Option<Limit>) {
    let mut let_in = Vec::new();
    for address in from.into_iter().take(10_000) {
        match relay.shared.arrive(address) {
            Ok(arrived) => let_in.push(arrived),
            Err(limit) => return (let_in, Some(limit)),
        }
    }
    (let_in, None)
}

fn at(address: &str) -> SocketAddr {
    SocketAddr::new(address.parse().unwrap(), 4433)
}

/// `address`, again and again.
fn again(address: &str) -> impl Iterator<Item = SocketAddr> {
    std::iter::repeat(at(address))
}

#[tokio::test]
async fn a_few_addresses_take_no_more_than_their_share_once_the_relay_is_nearly_full() {
    let relay = of_64_places("").await;
    // The first takes the relay until it is nearly full, then holds more
    // than its share and takes no more.
    let (first, turned) = until_turned_away(&relay.relay, again("192.0.2.1"));
    assert_eq!((first.len(), turned), (48, Some(Limit::Share)));
    // Each other takes its share of what is left, and no more.
    let (second, turned) = until_turned_away(&relay.relay, again("192.0.2.2"));
    assert_eq!((second.len(), turned), (4, Some(Limit::Share)));
    let (third, turned) = until_turned_away(&relay.relay, again("192.0.2.3"));
    assert_eq!((third.len(), turned), (4, Some(Limit::Share)));
    // So a newcomer still gets in, and nobody there was cut.
    let (newcomer, _) = until_turned_away(&relay.relay, again("198.51.100.7"));
    assert_eq!(newcomer.len(), 4);
    assert_eq!(first.len() + second.len() + third.len() + newcomer.len(), 60);
    // Once it is full, of unproved connections, a newcomer makes room by
    // ending one of the range with the most unproved, over its share: the
    // first's oldest, and only that one.
    let (last, _) = until_turned_away(&relay.relay, again("198.51.100.8"));
    assert_eq!(last.len(), 4);
    let (ninth, _) = until_turned_away(&relay.relay, again("198.51.100.9").take(1));
    assert_eq!(ninth.len(), 1, "no room was made");
    let mut everyone: Vec<_> = [first, second, third, newcomer, last, ninth].into_iter().flatten().collect();
    let ended: Vec<bool> = everyone.iter_mut().map(|(_, ended)| ended.now_or_never().is_some()).collect();
    assert!(ended[0] && ended.iter().filter(|ended| **ended).count() == 1, "{ended:?}");
    let counts = relay.relay.counts();
    assert!(counts.over_share == 5 && counts.full == 0 && counts.unproved_ended == 1, "{counts:?}");
    // Once every place there has proved a key, none can be ended for a
    // newcomer: it is turned away, the relay full.
    let limits = *relay.relay.shared.limits.borrow();
    assert!(everyone[1..].iter().all(|(arriving, _)| arriving.slot.prove(&limits) == Proof::Proved));
    assert_eq!(relay.relay.shared.arrive(at("203.0.113.1")).err(), Some(Limit::Connections));
}

#[tokio::test]
async fn one_home_using_many_of_its_64s_takes_no_more_than_one_address() {
    let relay = of_64_places("").await;
    // Each connection from a /64 of its own, all in one /56.
    let home = (0..256).map(|i| at(&format!("2001:db8:1:{:x}::1", 0x100 + i)));
    let (taken, turned) = until_turned_away(&relay.relay, home);
    assert_eq!((taken.len(), turned), (48, Some(Limit::Share)));
    // Another /56 of the same /48 is the same block: no more for it.
    assert_eq!(until_turned_away(&relay.relay, again("2001:db8:1:200::1")).0.len(), 0);
    // An address elsewhere still gets in.
    assert_eq!(until_turned_away(&relay.relay, again("2001:db8:9::1")).0.len(), 4);
}

#[tokio::test]
async fn with_no_limits_file_one_home_still_waits_no_more_than_its_ranges_let_it() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let home = (0..256).map(|i| at(&format!("2001:db8:1:{:x}::1", 0x100 + i)));
    let (unproved, turned) = until_turned_away(&relay.relay, home);
    assert_eq!((unproved.len(), turned), (32, Some(Limit::Unproved)));
}

#[tokio::test]
async fn the_relays_own_rate_turns_the_next_away_and_no_range_past_its_own_uses_it_up() {
    let limits = "[relay]\nhandshakes_per_second = 1\nhandshake_burst = 3\n[address]\nhandshake_burst = 1\n";
    let relay = TestRelay::with(Some(limits), Timers::default()).await;
    let first = relay.relay.shared.arrive(at("192.0.2.1")).ok();
    // Past its own rate: turned away, and the relay's rate untouched.
    for _ in 0..10 {
        assert_eq!(relay.relay.shared.arrive(at("192.0.2.1")).err(), Some(Limit::TooFast));
    }
    let others: Vec<_> = ["192.0.2.2", "192.0.2.3"].map(|from| relay.relay.shared.arrive(at(from)).ok()).into();
    assert!(first.is_some() && others.iter().all(Option::is_some));
    assert_eq!(relay.relay.shared.arrive(at("192.0.2.4")).err(), Some(Limit::RelayTooFast));
    let counts = relay.relay.counts();
    assert_eq!((counts.too_fast, counts.relay_too_fast), (10, 1), "{counts:?}");
}

#[tokio::test]
async fn telling_one_turned_away_for_its_ranges_rate_is_a_handshake_of_the_relays() {
    let limits = "[relay]\nhandshakes_per_second = 1\nhandshake_burst = 2\n[address]\nhandshake_burst = 1\n";
    let relay = TestRelay::with(Some(limits), Timers::default()).await;
    let _first = relay.relay.shared.arrive(at("192.0.2.1")).ok().unwrap();
    // Turned away for its rate, and told so: telling takes the relay's
    // last handshake, so the next address is past the relay's rate, and
    // the next one turned away is told nothing.
    let told = |relay: &crate::server::Relay| match relay.shared.arrive_or_tell(at("192.0.2.1")) {
        Err(refusal) => (refusal.limit, refusal.telling.is_some()),
        Ok(_) => panic!("let in past its rate"),
    };
    assert_eq!(told(&relay.relay), (Limit::TooFast, true));
    assert_eq!(relay.relay.shared.arrive(at("192.0.2.2")).err(), Some(Limit::RelayTooFast));
    assert_eq!(told(&relay.relay), (Limit::TooFast, false));
}
