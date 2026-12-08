//! A limits file's numbers, what it leaves out, and what it can't say.

use super::*;

#[test]
fn nothing_set_is_no_limit_but_the_relays_use_and_a_ranges() {
    assert_eq!(Limits::parse("").unwrap(), Limits::default());
    let none = Limits::default();
    assert_eq!(none.key.rate(), None);
    assert_eq!((none.key.connections, none.key.machines), (None, None));
    let relay = none.relay;
    assert_eq!(relay.connections.get(), 1024);
    assert_eq!(none.relay_handshakes(), Rate { per_second: 256.0, burst: 1024.0 });
    assert_eq!(none.relay_unproved(), 256);
    // A range's share of the unproved: a sixteenth.
    assert_eq!(none.unproved_share(), 16);
    assert_eq!((relay.telling(), relay.ranges()), (64, 65_536));
    assert_eq!((relay.nearly_full(), relay.fair_share()), (768, 64));
    let address = none.range(Level::Address);
    assert_eq!((address.unproved, address.proved), (16, 256));
    assert_eq!(address.handshakes, Rate { per_second: 32.0, burst: 64.0 });
    let home = none.range(Level::Ipv6Prefix56);
    assert_eq!((home.unproved, home.proved), (32, 256));
    assert_eq!(home.handshakes, Rate { per_second: 64.0, burst: 128.0 });
    let site = none.range(Level::Ipv6Prefix48);
    assert_eq!((site.unproved, site.proved), (64, 512));
    assert_eq!(site.handshakes, Rate { per_second: 128.0, burst: 256.0 });
}

#[test]
fn a_relay_sized_by_its_connections_alone_has_the_rest_in_proportion() {
    let big = Limits::parse("[relay]\nconnections = 100000\n").unwrap();
    assert_eq!(big.relay_handshakes(), Rate { per_second: 25_000.0, burst: 100_000.0 });
    assert_eq!(big.relay_unproved(), 25_000);
    let big = big.relay;
    assert_eq!((big.telling(), big.ranges()), (6_250, 6_400_000));
    assert_eq!((big.nearly_full(), big.fair_share()), (75_000, 6_250));
    // A tiny one still lets one address do what its own limits let it,
    // as they are set, and tells a few.
    let tiny = Limits::parse("[relay]\nconnections = 1\n").unwrap();
    assert_eq!((tiny.relay.telling(), tiny.relay.nearly_full(), tiny.relay.fair_share()), (4, 1, 1));
    assert_eq!((tiny.relay_handshakes(), tiny.relay_unproved()), (Rate { per_second: 32.0, burst: 64.0 }, 16));
    // A share is never less than two, so a range holding one keeps its
    // protection on a relay of any size.
    assert_eq!(tiny.unproved_share(), 2);
    let text = "[relay]\nconnections = 1\n[address]\nhandshakes_per_second = 5\nhandshake_burst = 7\nunproved = 3\n";
    let set = Limits::parse(text).unwrap();
    assert_eq!((set.relay_handshakes(), set.relay_unproved()), (Rate { per_second: 5.0, burst: 7.0 }, 3));
}

#[test]
fn every_number_reads_from_the_file() {
    let text = "[relay]\nconnections = 100\nhandshakes_per_second = 10\nhandshake_burst = 20\ntelling = 5\nunproved = 30\n\
                ranges = 300\nnearly_full_percent = 50\nfair_shares = 10\n\
                [key]\nbytes_per_second = 262144\nburst_bytes = 4194304\nmachines = 16\nconnections = 4\n\
                [address]\nunproved = 4\nproved = 100\nhandshakes_per_second = 8\nhandshake_burst = 12\n\
                [ipv6_56]\nunproved = 5\nproved = 101\n[ipv6_48]\nhandshakes_per_second = 9\n";
    let limits = Limits::parse(text).unwrap();
    assert_eq!((limits.relay_handshakes(), limits.relay_unproved()), (Rate { per_second: 10.0, burst: 20.0 }, 30));
    let relay = limits.relay;
    assert_eq!((relay.telling(), relay.ranges(), relay.nearly_full(), relay.fair_share()), (5, 300, 50, 10));
    assert_eq!(limits.key.rate(), Some(Rate { per_second: 262_144.0, burst: 4_194_304.0 }));
    assert_eq!(limits.key.machines.map(NonZeroU32::get), Some(16));
    assert_eq!(limits.key.connections.map(NonZeroU32::get), Some(4));
    let address = limits.range(Level::Address);
    assert_eq!((address.unproved, address.proved), (4, 100));
    assert_eq!(address.handshakes, Rate { per_second: 8.0, burst: 12.0 });
    // What a range's table leaves out is its own level's default.
    let home = limits.range(Level::Ipv6Prefix56);
    assert_eq!((home.unproved, home.proved, home.handshakes.burst), (5, 101, 128.0));
    let site = limits.range(Level::Ipv6Prefix48);
    assert_eq!((site.proved, site.handshakes), (512, Rate { per_second: 9.0, burst: 256.0 }));
}

#[test]
fn a_burst_left_out_is_a_seconds_worth() {
    let limits = Limits::parse("[key]\nbytes_per_second = 2000\n").unwrap();
    assert_eq!(limits.key.rate(), Some(Rate { per_second: 2000.0, burst: 2000.0 }));
}

#[test]
fn a_file_that_says_something_else_is_refused() {
    for bad in [
        "[key]\nbytes_per_second = 0\n",
        "[key]\nbytes_per_second = 1199\n",
        "[key]\nbytes_per_second = -5\n",
        "[key]\nburst_bytes = 100\n",
        "[key]\nbytes_a_second = 100\n",
        "[adress]\nunproved = 1\n",
        "[address]\nconnections = 16\n",
        "[address]\nunproved = 0\n",
        "[address]\nproved = 0\n",
        "[address]\nhandshakes_per_second = 0\n",
        "[ipv6_56]\nhandshake_burst = 0\n",
        "[ipv6_64]\nunproved = 1\n",
        "[ipv6_48]\nfair_shares = 2\n",
        "connections = 1\n",
        "[key]\nmachines = \"many\"\n",
        "[relay]\nconnections = 0\n",
        "[relay]\nmachines = 1\n",
        "[relay]\nnearly_full_percent = 0\n",
        "[relay]\nnearly_full_percent = 101\n",
        "[relay]\nfair_shares = 0\n",
        "[relay]\nconnections = 10\nranges = 29\n",
        "[key",
    ] {
        assert!(Limits::parse(bad).is_err(), "{bad}");
    }
    assert!(Limits::parse("[relay]\nconnections = 10\nranges = 30\n").is_ok());
}
