//! What ranges of addresses are let hold, counted at every level, what is
//! remembered of them, and what is forgotten.

use super::*;
use std::net::Ipv6Addr;
use std::time::Duration;

fn limits(text: &str) -> Limits {
    Limits::parse(text).unwrap()
}

fn ip(address: &str) -> IpAddr {
    address.parse().unwrap()
}

/// Let one more from `address` wait, as the relay's admission does once
/// nothing of the relay's own turns it away: whether its ranges let it.
fn wait(addresses: &mut Addresses, address: IpAddr, limits: &Limits, now: Instant) -> bool {
    let room = addresses.rates_have_room(address, limits, now)
        && addresses.unproved_has_room(address, limits)
        && addresses.can_remember(address, limits.relay.ranges());
    if room {
        addresses.arrive(address, limits, now);
    }
    room
}

/// How many of `from`, in turn, are let wait, and then how many of those
/// prove a key, tried up to a bound so a limit that is missing fails here
/// and never loops.
fn unproved_and_proved(
    addresses: &mut Addresses,
    from: impl IntoIterator<Item = IpAddr>,
    limits: &Limits,
) -> (usize, usize) {
    let now = Instant::now();
    let waited: Vec<IpAddr> =
        from.into_iter().take(10_000).filter(|&address| wait(addresses, address, limits, now)).collect();
    let proved = waited.iter().filter(|&&address| addresses.prove(address, limits)).count();
    (waited.len(), proved)
}

/// `count` addresses in /64s of their own from `start`, each `step` /64s
/// from the last.
fn many_64s(start: &str, count: u64, step: u64) -> impl Iterator<Item = IpAddr> {
    let IpAddr::V6(start) = ip(start) else { panic!("{start} is no IPv6 address") };
    (0..count).map(move |i| IpAddr::V6(Ipv6Addr::from_bits(start.to_bits() + (u128::from(i * step) << 64))))
}

/// Room for as many new connections as the tests make, so only what each
/// tests turns any away.
const FAST: &str = "handshakes_per_second = 100000\nhandshake_burst = 100000\n";

/// [`FAST`] for every range, and more for each: an address's, a /56's
/// and a /48's.
fn fast(address: &str, home: &str, block: &str) -> Limits {
    limits(&format!("[address]\n{FAST}{address}[ipv6_56]\n{FAST}{home}[ipv6_48]\n{FAST}{block}"))
}

#[test]
fn with_no_limits_file_an_address_still_has_only_so_many_unproved_and_proved() {
    let (mut addresses, defaults) = (Addresses::default(), Limits::default());
    let one = |address: &str| std::iter::repeat_n(ip(address), 100);
    assert_eq!(unproved_and_proved(&mut addresses, one("192.0.2.1"), &defaults), (16, 16));
    assert_eq!(unproved_and_proved(&mut addresses, one("192.0.2.2"), &defaults), (16, 16), "another has its own");
    // Proved ones no longer wait: 256 prove, and the next waits unproved.
    let (mut addresses, fast) = (Addresses::default(), fast("", "", ""));
    let (mut waited, mut proved) = (0, 0);
    for _ in 0..20 {
        let (w, p) = unproved_and_proved(&mut addresses, std::iter::repeat_n(ip("192.0.2.1"), 16), &fast);
        (waited, proved) = (waited + w, proved + p);
    }
    assert_eq!(proved, 256);
    assert!(waited > 256);
}

#[test]
fn a_home_or_a_block_is_counted_as_one_however_many_of_its_64s_it_uses() {
    let (mut addresses, defaults) = (Addresses::default(), fast("", "", ""));
    // Unproved: 32 in a /56, from each of its /64s once.
    let home = many_64s("2001:db8:1:100::1", 256, 1);
    assert_eq!(unproved_and_proved(&mut addresses, home, &defaults).0, 32);
    // 64 in a /48, from one /64 in each of its /56s.
    let block = many_64s("2001:db8:2::1", 256, 256);
    assert_eq!(unproved_and_proved(&mut addresses, block, &defaults).0, 64);
    // Proved: 256 in a /56 and 512 in a /48, whatever waits.
    let (mut addresses, roomy) = (Addresses::default(), fast("", "unproved = 1000\n", "unproved = 1000\n"));
    let home = many_64s("2001:db8:3:100::1", 256, 1).chain(many_64s("2001:db8:3:100::2", 256, 1));
    assert_eq!(unproved_and_proved(&mut addresses, home, &roomy).1, 256);
    let block = many_64s("2001:db8:4::1", 256, 256).chain(many_64s("2001:db8:4::2", 256, 256));
    assert_eq!(unproved_and_proved(&mut addresses, block.chain(many_64s("2001:db8:4::3", 256, 256)), &roomy).1, 512);
}

#[test]
fn a_place_is_given_back_at_every_level_as_its_connection_proves_or_goes() {
    let (mut addresses, limits, now) =
        (Addresses::default(), fast("unproved = 2\nproved = 1\n", "", ""), Instant::now());
    let here = ip("2001:db8:1:2::1");
    assert!(wait(&mut addresses, here, &limits, now) && wait(&mut addresses, here, &limits, now));
    assert!(!wait(&mut addresses, here, &limits, now));
    assert!(wait(&mut addresses, ip("2001:db8:1:3::1"), &limits, now), "another /64");
    assert!(addresses.prove(here, &limits));
    assert!(!addresses.prove(here, &limits), "one proved at most");
    assert!(wait(&mut addresses, here, &limits, now), "proved, it no longer waits");
    let home = Range::of(here).nth(1).unwrap();
    assert_eq!((addresses.used[&home].unproved, addresses.used[&home].proved), (3, 1));
    addresses.leave(here, Held::Proved, now);
    addresses.leave(here, Held::Unproved, now);
    assert_eq!((addresses.used[&home].unproved, addresses.used[&home].proved), (2, 0));
    assert!(addresses.prove(here, &limits));
}

#[test]
fn an_ipv6_address_is_counted_by_its_64_and_an_ipv4_one_as_itself() {
    let (mut addresses, limits, now) = (Addresses::default(), fast("unproved = 1\n", "", ""), Instant::now());
    let mut take = |address: &str| wait(&mut addresses, ip(address), &limits, now);
    assert!(take("2001:db8:1:2::1"));
    assert!(!take("2001:db8:1:2:ffff:ffff:ffff:ffff"));
    assert!(take("2001:db8:1:3::1"));
    assert!(take("192.0.2.1"));
    assert!(!take("::ffff:192.0.2.1"));
    assert!(take("192.0.2.2"));
}

#[test]
fn a_ranges_rate_counts_the_connections_taken_and_a_range_not_remembered_has_room() {
    let mut addresses = Addresses::default();
    let limits = limits(
        "[address]\nhandshakes_per_second = 2\nhandshake_burst = 4\nunproved = 100\n[ipv6_56]\nhandshake_burst = 6\n",
    );
    let (here, start) = (ip("2001:db8:1:2::1"), Instant::now());
    assert!(addresses.rates_have_room(here, &limits, start), "nothing remembered: room");
    assert_eq!((0..100).take_while(|_| wait(&mut addresses, here, &limits, start)).count(), 4);
    // Asking changes nothing: still none, however often asked.
    for _ in 0..10 {
        assert!(!addresses.rates_have_room(ip("2001:db8:1:2::2"), &limits, start), "one /64");
    }
    // Another /64 of the /56 has room of its own until the /56's six.
    let next = ip("2001:db8:1:3::1");
    assert_eq!((0..100).take_while(|_| wait(&mut addresses, next, &limits, start)).count(), 2);
    assert!(addresses.rates_have_room(ip("192.0.2.1"), &limits, start), "another address has its own");
    assert!(wait(&mut addresses, here, &limits, start + Duration::from_millis(500)), "half a second, one more");
}

/// Tell one more refusal from `address`, as the relay's admission does
/// once its own rate has room: whether its range may be told one.
fn tell(addresses: &mut Addresses, address: IpAddr, most: usize, now: Instant) -> bool {
    let told = addresses.may_tell(address, most, now);
    if told {
        addresses.hold_telling(address, now);
    }
    told
}

#[test]
fn a_range_is_told_only_so_many_refusals_at_once_and_so_often_in_its_widest() {
    let (mut addresses, start) = (Addresses::default(), Instant::now());
    let (here, elsewhere) = (ip("2001:db8:1:2::1"), ip("2001:db8:1:ff00::1"));
    assert!(tell(&mut addresses, here, 100, start) && tell(&mut addresses, elsewhere, 100, start));
    assert!(!tell(&mut addresses, here, 100, start), "a third told at once in one /48");
    // Only the widest is remembered for telling.
    assert_eq!(addresses.len(), 1);
    addresses.release_telling(here, start);
    addresses.release_telling(elsewhere, start);
    for _ in 0..2 {
        assert!(tell(&mut addresses, here, 100, start));
        addresses.release_telling(here, start);
    }
    assert!(!tell(&mut addresses, here, 100, start), "a fifth told after a quiet time");
    assert!(tell(&mut addresses, here, 100, start + Duration::from_millis(500)), "told at two a second");
    // A range not remembered is told only if there is room to remember
    // it, and asking remembers nothing.
    assert!(!tell(&mut addresses, ip("192.0.2.1"), 1, start));
    assert!(!addresses.may_tell(ip("192.0.2.1"), 1, start) && addresses.len() == 1);
}

#[test]
fn a_range_holding_its_share_is_known_at_every_level() {
    let (mut addresses, limits) = (Addresses::default(), fast("", "", ""));
    let home: Vec<IpAddr> = many_64s("2001:db8:1:100::1", 4, 1).collect();
    assert_eq!(unproved_and_proved(&mut addresses, home.clone(), &limits), (4, 4));
    assert_eq!(unproved_and_proved(&mut addresses, home.clone(), &limits).0, 4);
    // Each /64 holds 2; the /56 and the /48 they share hold 8.
    assert!(addresses.holds_its_share(home[0], 8) && !addresses.holds_its_share(home[0], 9));
    assert!(addresses.holds_its_share(ip("2001:db8:1:1ff::1"), 8), "another /64 of the same /56");
    assert!(addresses.holds_its_share(ip("2001:db8:1:200::1"), 8), "another /56 of the same /48");
    assert!(!addresses.holds_its_share(ip("2001:db8:2::1"), 1), "another /48");
}

#[test]
fn only_ranges_not_remembered_take_room_to_remember() {
    let (mut addresses, limits, now) = (Addresses::default(), fast("", "", ""), Instant::now());
    assert!(addresses.can_remember(ip("2001:db8:1:2::1"), 3) && !addresses.can_remember(ip("2001:db8:1:2::1"), 2));
    assert!(wait(&mut addresses, ip("2001:db8:1:2::1"), &limits, now));
    assert!(addresses.can_remember(ip("2001:db8:1:3::1"), 4), "only its /64 is new");
    assert!(!addresses.can_remember(ip("2001:db8:1:3::1"), 3));
}

#[test]
fn a_range_that_drew_past_its_share_of_the_relays_rate_is_known_until_it_is_paid() {
    let (mut addresses, limits, start) = (Addresses::default(), fast("", "", ""), Instant::now());
    let share = Rate { per_second: 1.0, burst: 2.0 };
    let here = ip("192.0.2.1");
    assert!(wait(&mut addresses, here, &limits, start));
    let widest = Range::widest(here);
    assert!(addresses.within_share(widest, share, start));
    for _ in 0..3 {
        addresses.draw(widest, share, start);
    }
    assert!(!addresses.within_share(widest, share, start), "three past a share of two");
    assert!(!addresses.within_share(widest, share, start + Duration::from_millis(500)));
    assert!(addresses.within_share(widest, share, start + Duration::from_secs(2)));
    assert!(addresses.within_share(Range::widest(ip("192.0.2.2")), share, start), "another drew nothing");
}

#[test]
fn a_range_is_forgotten_once_it_holds_nothing_and_its_rates_are_owed_nothing_and_not_before() {
    let (mut addresses, limits, start) = (Addresses::default(), Limits::default(), Instant::now());
    let address = |i: u32| IpAddr::from((0xc000_0200 + i).to_be_bytes());
    for i in 0..10 {
        assert!(wait(&mut addresses, address(i), &limits, start));
    }
    // Holding a place, none is due.
    addresses.sweep(&limits, start + Duration::from_secs(60), 100);
    assert_eq!(addresses.len(), 10);
    for i in 1..10 {
        addresses.leave(address(i), Held::Unproved, start);
    }
    // Due at once, but owed a handshake each for a moment: looked at, and
    // put back until then.
    addresses.sweep(&limits, start, 100);
    assert_eq!(addresses.len(), 10);
    // Then forgotten, no more than asked for each time.
    let later = start + Duration::from_secs(10);
    addresses.sweep(&limits, later, 4);
    assert_eq!(addresses.len(), 6, "four due looked at and forgotten");
    addresses.sweep(&limits, later, 100);
    assert_eq!(addresses.len(), 1, "what holds a place stays");
    assert!(addresses.holds_its_share(address(0), 1));
    // One that holds again leaves the queue: it is never forgotten while
    // it holds.
    assert!(wait(&mut addresses, address(5), &limits, later));
    addresses.leave(address(5), Held::Unproved, later);
    assert!(wait(&mut addresses, address(5), &limits, later));
    addresses.sweep(&limits, later + Duration::from_secs(60), 100);
    assert!(addresses.holds_its_share(address(5), 1));
}
