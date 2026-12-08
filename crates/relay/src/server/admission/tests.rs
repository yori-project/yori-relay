//! Who the relay's admission lets in, at times the tests choose: nothing
//! turned away uses up anyone's rate or memory, the relay's rate is
//! shared fairly once it runs low, and connections that never finish
//! their handshake keep nobody out for long.

use super::*;
use futures_util::FutureExt as _;
use std::net::Ipv6Addr;
use std::time::Duration;

fn limits(text: &str) -> Limits {
    Limits::parse(text).unwrap()
}

fn ip(address: &str) -> IpAddr {
    address.parse().unwrap()
}

/// Room for as many new connections from a range as the tests make.
const FAST: &str = "handshakes_per_second = 100000\nhandshake_burst = 100000\n";

#[test]
fn one_address_past_its_rate_never_uses_up_the_relays_by_asking_to_be_told() {
    // Every range's share is the whole rate, so only telling's own
    // bounds keep the address from using it up.
    let text =
        "[relay]\nhandshakes_per_second = 1\nhandshake_burst = 8\nfair_shares = 1\n[address]\nhandshake_burst = 1\n";
    let limits = limits(text);
    let (mut admission, now) = (Admission::default(), Instant::now());
    assert!(admission.arrive(ip("192.0.2.1"), &limits, now).is_ok());
    // It loops: turned away for its rate, and asks to be told each time.
    for _ in 0..10_000 {
        assert_eq!(admission.arrive(ip("192.0.2.1"), &limits, now).err(), Some(Limit::TooFast));
        if admission.tell(ip("192.0.2.1"), &limits, now) {
            admission.ranges.release_telling(ip("192.0.2.1"), now);
        }
    }
    // Told at most what its range may be told: the relay has room left.
    assert!(admission.arrive(ip("192.0.2.2"), &limits, now).is_ok());
}

#[test]
fn a_48_trying_a_fresh_64_each_time_never_fills_the_ranges_remembered() {
    let (mut admission, defaults, now) = (Admission::default(), Limits::default(), Instant::now());
    let IpAddr::V6(start) = ip("2001:db8:1::1") else { unreachable!() };
    for i in 0..100_000u128 {
        let fresh = IpAddr::V6(Ipv6Addr::from_bits(start.to_bits() + ((i % 65_536) << 64)));
        if let Ok((entry, _ended)) = admission.arrive(fresh, &defaults, now) {
            admission.leave(entry, now);
        }
    }
    // Only the /48's rate's worth were taken, and so remembered.
    assert!(admission.ranges.len() <= 2 * 256 + 1, "{} remembered", admission.ranges.len());
    assert!(admission.arrive(ip("192.0.2.1"), &defaults, now).is_ok(), "a newcomer from elsewhere");
}

#[test]
fn arrivals_turned_away_spend_nothing_of_the_relays_rate() {
    let limits =
        limits("[relay]\nconnections = 2\nhandshakes_per_second = 1\nhandshake_burst = 3\nnearly_full_percent = 100\n");
    let (mut admission, now) = (Admission::default(), Instant::now());
    // Both proved: nothing unproved to make room by ending.
    let (first, _) = admission.arrive(ip("192.0.2.1"), &limits, now).unwrap();
    let (second, _) = admission.arrive(ip("192.0.2.2"), &limits, now).unwrap();
    assert_eq!((admission.prove(first, &limits), admission.prove(second, &limits)), (Proof::Proved, Proof::Proved));
    for _ in 0..1000 {
        assert_eq!(admission.arrive(ip("192.0.2.3"), &limits, now).err(), Some(Limit::Connections));
    }
    admission.leave(first, now);
    assert!(admission.arrive(ip("192.0.2.4"), &limits, now).is_ok(), "the third handshake was left");
}

#[test]
fn once_the_relays_rate_runs_low_a_range_that_drew_past_its_share_is_turned_away_first() {
    // Sixteen at once, a sixteenth each: a share of one.
    let limits = limits(&format!("[relay]\nhandshakes_per_second = 1\nhandshake_burst = 16\n[address]\n{FAST}"));
    let (mut admission, now) = (Admission::default(), Instant::now());
    let mut drawn = 0;
    while let Ok((entry, _)) = admission.arrive(ip("192.0.2.1"), &limits, now) {
        admission.leave(entry, now);
        drawn += 1;
    }
    // It drew until only a quarter of the rate was left, then no more.
    assert_eq!(drawn, 13);
    assert_eq!(admission.arrive(ip("192.0.2.1"), &limits, now).err(), Some(Limit::RelayTooFast));
    // Others, within their share, take what is left.
    for other in ["192.0.2.2", "192.0.2.3", "192.0.2.4"] {
        assert!(admission.arrive(ip(other), &limits, now).is_ok(), "{other}");
    }
    assert_eq!(admission.arrive(ip("192.0.2.5"), &limits, now).err(), Some(Limit::RelayTooFast), "none left");
}

#[test]
fn on_a_small_relay_one_unproved_connection_from_a_range_keeps_its_protection() {
    // 64 connections: 16 may wait, and a range's share of them is two,
    // never one, so a range with one unproved is under it.
    let limits = limits("[relay]\nconnections = 64\n");
    assert_eq!((limits.relay_unproved(), limits.unproved_share()), (16, 2));
    let (mut admission, start) = (Admission::default(), Instant::now());
    let mut unproved = Vec::new();
    for range in 0..16u32 {
        let at = start + Duration::from_millis(range.into());
        unproved.push(admission.arrive(IpAddr::from((0xc000_0200 + range).to_be_bytes()), &limits, at).unwrap());
    }
    // Others rotating in can't end one before it has had its 2 s.
    let newcomer = ip("198.51.100.7");
    let young = start + UNPROVED_AT_LEAST - Duration::from_millis(100);
    assert_eq!(admission.arrive(newcomer, &limits, young).err(), Some(Limit::RelayUnproved));
    // Then the oldest makes room, and is told so; no other is.
    let later = start + UNPROVED_AT_LEAST;
    assert_eq!(admission.counts().turned_away.ended, 0);
    assert!(admission.arrive(newcomer, &limits, later).is_ok());
    assert_eq!(admission.counts().turned_away.ended, 1, "the one ended is counted");
    let (oldest, ended) = &mut unproved[0];
    assert_eq!(ended.now_or_never(), Some(()), "the oldest was ended");
    assert!(!admission.held.contains_key(oldest));
    assert!(unproved[1..].iter_mut().all(|(_, ended)| ended.now_or_never().is_none()), "no other was");
    // A range with as many unproved as any other makes no room.
    assert_eq!(admission.arrive(ip("192.0.2.5"), &limits, later).err(), Some(Limit::RelayUnproved));
}

#[test]
fn a_relay_full_of_connections_that_never_prove_a_key_makes_room_but_never_cuts_one_that_proved() {
    let limits = limits("[relay]\nconnections = 4\nnearly_full_percent = 100\n");
    let (mut admission, start) = (Admission::default(), Instant::now());
    let (proved, _) = admission.arrive(ip("192.0.2.1"), &limits, start).unwrap();
    assert_eq!(admission.prove(proved, &limits), Proof::Proved);
    let _stalled: Vec<_> = (0..3).map(|_| admission.arrive(ip("192.0.2.2"), &limits, start).unwrap()).collect();
    let later = start + UNPROVED_AT_LEAST;
    assert!(admission.arrive(ip("198.51.100.7"), &limits, later).is_ok());
    assert!(admission.held.contains_key(&proved), "the proved one is never ended");
    assert_eq!(admission.connections, 4);
}

#[test]
fn forgetting_keeps_up_with_remembering_however_fast_the_relay_takes_connections() {
    // A relay taking a million a second: in one tenth of a second, 100 000
    // ranges are remembered, each taken from and then holding nothing.
    let fast = "handshakes_per_second = 1000000\nhandshake_burst = 1000000\n";
    let limits = limits(&format!("[relay]\nconnections = 1000000\n{fast}[address]\n{FAST}"));
    let (mut admission, start) = (Admission::default(), Instant::now());
    for i in 0..100_000u32 {
        let (entry, _) = admission.arrive(IpAddr::from((0x0a00_0000 + i).to_be_bytes()), &limits, start).unwrap();
        admission.leave(entry, start);
    }
    // Once their rates are owed nothing, one sweep forgets them all.
    admission.sweep(&limits, start + Duration::from_secs(60), Duration::from_millis(100));
    assert_eq!(admission.counts().ranges, 0);
}

#[test]
fn a_sweep_above_its_least_looks_at_what_the_relays_rate_could_have_remembered_meanwhile() {
    // At 10 000 a second, a tenth of a second remembers 3000 ranges at
    // most (three a handshake): a sweep looks at four times that, 12 000.
    let (mut admission, start) = (Admission::default(), Instant::now());
    let fast = limits(&format!("[address]\n{FAST}[relay]\nhandshakes_per_second = 100000\nhandshake_burst = 100000\n"));
    for i in 0..20_000u32 {
        let (entry, _) = admission.arrive(IpAddr::from((0x0a00_0000 + i).to_be_bytes()), &fast, start).unwrap();
        admission.leave(entry, start);
    }
    let rated = limits("[relay]\nhandshakes_per_second = 10000\n");
    admission.sweep(&rated, start + Duration::from_secs(60), Duration::from_millis(100));
    assert_eq!(admission.counts().ranges, 20_000 - 12_000);
}

#[test]
fn a_sweep_does_no_more_than_the_relays_rate_could_have_remembered_meanwhile() {
    let (mut admission, defaults, start) = (Admission::default(), Limits::default(), Instant::now());
    let fast = limits(&format!("[address]\n{FAST}[relay]\nhandshakes_per_second = 100000\nhandshake_burst = 100000\n"));
    for i in 0..5000u32 {
        let (entry, _) = admission.arrive(IpAddr::from((0x0a00_0000 + i).to_be_bytes()), &fast, start).unwrap();
        admission.leave(entry, start);
    }
    // At the default rate, 256 a second, a tenth of a second remembers 77
    // ranges at most: a sweep looks at no more than its least, 1024.
    admission.sweep(&defaults, start + Duration::from_secs(60), Duration::from_millis(100));
    assert_eq!(admission.counts().ranges, 5000 - SWEPT_AT_LEAST);
}

#[test]
fn ranges_at_their_share_of_the_unproved_give_way_however_young_and_those_under_it_are_protected() {
    // 32 may wait; with 16 shares, a range's share is 2.
    let limits = limits("[relay]\nunproved = 32\n");
    let start = Instant::now();
    // Sixteen ranges, each at its share, cycling their connections faster
    // than any would lose its protection.
    let (mut admission, mut at_share) = (Admission::default(), Vec::new());
    for range in 0..16u32 {
        for _ in 0..2 {
            at_share.push(admission.arrive(IpAddr::from((0xc000_0200 + range).to_be_bytes()), &limits, start).unwrap());
        }
    }
    assert!(admission.arrive(ip("198.51.100.7"), &limits, start).is_ok(), "a newcomer was kept out");
    // Thirty-two ranges each under it, young: protected.
    let (mut admission, mut under) = (Admission::default(), Vec::new());
    for range in 0..32u32 {
        under.push(admission.arrive(IpAddr::from((0xc000_0300 + range).to_be_bytes()), &limits, start).unwrap());
    }
    assert_eq!(admission.arrive(ip("198.51.100.7"), &limits, start).err(), Some(Limit::RelayUnproved));
    assert!(admission.arrive(ip("198.51.100.7"), &limits, start + UNPROVED_AT_LEAST).is_ok());
}

#[test]
fn a_connection_ended_before_its_proof_came_is_told_apart_from_one_whose_range_is_full() {
    let limits = limits("[address]\nproved = 1\n");
    let (mut admission, now) = (Admission::default(), Instant::now());
    let (first, _) = admission.arrive(ip("192.0.2.1"), &limits, now).unwrap();
    let (second, _) = admission.arrive(ip("192.0.2.1"), &limits, now).unwrap();
    assert_eq!(admission.prove(first, &limits), Proof::Proved);
    assert_eq!(admission.prove(second, &limits), Proof::RangeFull);
    let (ended, _) = admission.arrive(ip("192.0.2.2"), &limits, now).unwrap();
    admission.leave(ended, now);
    assert_eq!(admission.prove(ended, &limits), Proof::Ended);
}

#[test]
fn a_refusal_the_relay_has_no_rate_to_tell_spends_and_remembers_nothing() {
    let limits = limits("[relay]\nconnections = 1\nhandshakes_per_second = 1\nhandshake_burst = 1\n");
    let (mut admission, now) = (Admission::default(), Instant::now());
    let (only, _) = admission.arrive(ip("192.0.2.1"), &limits, now).unwrap();
    assert_eq!(admission.prove(only, &limits), Proof::Proved);
    assert_eq!(admission.arrive(ip("192.0.2.2"), &limits, now).err(), Some(Limit::Connections));
    assert_eq!(admission.ranges.len(), 1);
    assert!(!admission.tell(ip("192.0.2.2"), &limits, now), "no rate left to tell it");
    // A range's budget for telling lives in what is remembered of it, so
    // one left unremembered has spent none of it.
    assert_eq!(admission.ranges.len(), 1, "its range was remembered for nothing");
}

#[test]
fn an_unproved_connection_turned_away_is_counted_once_however_its_end_and_its_going_meet() {
    let limits = limits("[relay]\nunproved = 2\n");
    let (mut admission, start) = (Admission::default(), Instant::now());
    // Ended to make room, then its task gives its place back: once.
    let (first, _) = admission.arrive(ip("192.0.2.1"), &limits, start).unwrap();
    let _second = admission.arrive(ip("192.0.2.1"), &limits, start).unwrap();
    let _newcomer = admission.arrive(ip("198.51.100.7"), &limits, start).unwrap();
    admission.leave(first, start);
    let counts = admission.counts().turned_away;
    assert_eq!((counts.ended, counts.gone_unproved), (1, 0));
    // Gone before proving a key: once. Proved, then gone: not at all.
    let (mut admission, limits) = (Admission::default(), Limits::default());
    let (gone, _) = admission.arrive(ip("203.0.113.1"), &limits, start).unwrap();
    admission.leave(gone, start);
    let (proved, _) = admission.arrive(ip("203.0.113.2"), &limits, start).unwrap();
    assert_eq!(admission.prove(proved, &limits), Proof::Proved);
    admission.leave(proved, start);
    let counts = admission.counts().turned_away;
    assert_eq!((counts.ended, counts.gone_unproved), (0, 1));
}

#[test]
fn a_range_at_its_share_of_the_unproved_gives_way_to_one_with_fewer_already_holding_one() {
    // 64 connections: 16 may wait, a range's share of them two. Seven
    // ranges at their share, an honest address with one unproved, and one more
    // range with one unproved fill them, all young.
    let limits = limits("[relay]\nconnections = 64\n");
    let (mut admission, start) = (Admission::default(), Instant::now());
    let mut held = Vec::new();
    for range in 0..7u32 {
        for _ in 0..2 {
            held.push(admission.arrive(IpAddr::from((0xc000_0200 + range).to_be_bytes()), &limits, start).unwrap());
        }
    }
    let honest = ip("198.51.100.7");
    held.push(admission.arrive(honest, &limits, start).unwrap());
    held.push(admission.arrive(ip("203.0.113.1"), &limits, start).unwrap());
    // The second machine behind the honest address ends one of a range at
    // its share, which waits more than its own.
    assert!(admission.arrive(honest, &limits, start).is_ok(), "kept out by ranges at their share");
}

/// A relay of four connections, nearly full only once full, whose fair
/// share is one: so a range holding two is over it.
fn four_with_a_share_of_one() -> Limits {
    limits(&format!("[relay]\nconnections = 4\nfair_shares = 4\nnearly_full_percent = 100\n{FAST}[address]\n{FAST}"))
}

/// Let in and prove a connection from `address` at `now`: its entry, and
/// what resolves if it is ended.
fn proved(admission: &mut Admission, address: &str, limits: &Limits, now: Instant) -> (Entry, Ended) {
    let (entry, ended) = admission.arrive(ip(address), limits, now).unwrap();
    assert_eq!(admission.prove(entry, limits), Proof::Proved);
    (entry, ended)
}

#[test]
fn a_quiet_place_counts_as_proved_and_a_full_relay_of_them_within_their_shares_takes_no_more() {
    // Four places, a share of four: no range is over its share.
    let limits = limits(&format!("[relay]\nconnections = 4\nfair_shares = 1\n{FAST}[address]\n{FAST}"));
    let (mut admission, now) = (Admission::default(), Instant::now());
    for (at, address) in ["192.0.2.1", "192.0.2.1", "192.0.2.2", "192.0.2.3"].into_iter().enumerate() {
        let (entry, _) = proved(&mut admission, address, &limits, now);
        admission.go_quiet(entry, now + Duration::from_secs(at as u64));
    }
    assert_eq!(admission.arrive(ip("198.51.100.1"), &limits, now).err(), Some(Limit::Connections));
    assert_eq!(admission.counts().quiet_ended, 0);
}

#[test]
fn a_full_relay_ends_the_longest_quiet_place_of_a_range_over_its_share_for_a_newcomer() {
    let (limits, now) = (four_with_a_share_of_one(), Instant::now());
    let mut admission = Admission::default();
    // Two quiet places of one address, over its share, the older second;
    // one of another, at its share; and one there, not quiet.
    let (younger, mut younger_ended) = proved(&mut admission, "192.0.2.1", &limits, now);
    let (older, older_ended) = proved(&mut admission, "192.0.2.1", &limits, now);
    let (within, mut within_ended) = proved(&mut admission, "192.0.2.2", &limits, now);
    let (_there, mut there_ended) = proved(&mut admission, "192.0.2.3", &limits, now);
    admission.go_quiet(younger, now + Duration::from_secs(2));
    admission.go_quiet(older, now + Duration::from_secs(1));
    admission.go_quiet(within, now);

    assert!(admission.arrive(ip("198.51.100.1"), &limits, now).is_ok(), "the newcomer was turned away");
    assert!(older_ended.now_or_never().is_some(), "the longest quiet of the range over its share was kept");
    for (ended, which) in [(&mut younger_ended, "younger"), (&mut within_ended, "within"), (&mut there_ended, "there")]
    {
        assert!(ended.now_or_never().is_none(), "the {which} one was ended");
    }
    // Counted as a quiet place ended, never as one turned away.
    assert_eq!((admission.counts().quiet_ended, admission.counts().turned_away.ended), (1, 0));
    // Its range is at its share now: nothing more of it is over.
    assert_eq!(admission.arrive(ip("198.51.100.2"), &limits, now).err(), Some(Limit::Connections));
}

#[test]
fn a_quiet_place_is_ended_only_when_that_lets_the_newcomer_in() {
    let now = Instant::now();
    // A full relay: two quiet places of a range over its share, an
    // unproved connection from the newcomer's address, which may have no
    // more, and one proved.
    let text = format!(
        "[relay]\nconnections = 4\nfair_shares = 4\nnearly_full_percent = 100\nunproved = 4\n{FAST}[address]\n\
         unproved = 1\n{FAST}"
    );
    let (limits, mut admission) = (Limits::parse(&text).unwrap(), Admission::default());
    let (first, first_ended) = proved(&mut admission, "192.0.2.1", &limits, now);
    let (second, _) = proved(&mut admission, "192.0.2.1", &limits, now);
    admission.go_quiet(first, now);
    admission.go_quiet(second, now);
    let _unproved = admission.arrive(ip("198.51.100.1"), &limits, now).unwrap();
    let _proved = proved(&mut admission, "192.0.2.3", &limits, now);
    assert_eq!(admission.arrive(ip("198.51.100.1"), &limits, now).err(), Some(Limit::Unproved));
    assert!(first_ended.now_or_never().is_none(), "a quiet place was ended for a newcomer turned away");
    assert_eq!(admission.counts().quiet_ended, 0);
}

#[test]
fn a_relay_full_of_unproved_connections_alone_ends_no_quiet_place_for_room() {
    // Ending a quiet place frees no room among the unproved.
    let now = Instant::now();
    let text = format!("[relay]\nconnections = 8\nfair_shares = 8\nunproved = 1\n{FAST}[address]\n{FAST}");
    let (limits, mut admission) = (Limits::parse(&text).unwrap(), Admission::default());
    let (quiet, quiet_ended) = proved(&mut admission, "192.0.2.1", &limits, now);
    let (also_quiet, _) = proved(&mut admission, "192.0.2.1", &limits, now);
    admission.go_quiet(quiet, now);
    admission.go_quiet(also_quiet, now);
    let _unproved = admission.arrive(ip("198.51.100.7"), &limits, now).unwrap();
    assert_eq!(admission.arrive(ip("198.51.100.8"), &limits, now).err(), Some(Limit::RelayUnproved));
    assert!(quiet_ended.now_or_never().is_none(), "a quiet place was ended for room among the unproved");
}
