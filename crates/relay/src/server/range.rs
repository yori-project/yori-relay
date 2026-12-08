//! What a new connection is counted as by where it comes from: the **ranges**
//! it is in, each with limits of its own ([`super::limits::range`]).
//!
//! An IPv6 connection is in three: its /64 (what one network of a home
//! or an office is given), its /56 (what one home is usually given) and
//! its /48 (one site, or a tunnel's block), so a whole home or block
//! counts as one, however many of its addresses it uses. An IPv4 one is
//! in one, its own address. IPv4 addresses are scarce and cost money, so
//! many of them are no cheaper to an attacker than many keys are to
//! anyone, while a /24 is often shared by unrelated customers (a
//! carrier's, a host's): counting one as a single range would turn them
//! away together. What many addresses can take is bounded by the relay's
//! own limits instead: its handshake rate, and the fair share each range
//! may hold once it is nearly full.

use std::net::{IpAddr, Ipv6Addr};

/// How wide a range is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Level {
    /// One address: an IPv4 address, or an IPv6 /64.
    Address,
    /// An IPv6 /56.
    Ipv6Prefix56,
    /// An IPv6 /48.
    Ipv6Prefix48,
}

impl Level {
    /// How many leading bits of an IPv6 address name a range of this
    /// level.
    fn ipv6_bits(self) -> u32 {
        match self {
            Level::Address => 64,
            Level::Ipv6Prefix56 => 56,
            Level::Ipv6Prefix48 => 48,
        }
    }
}

/// The levels an IPv4 address's ranges are of, and an IPv6 address's,
/// narrowest first.
const IPV4: &[Level] = &[Level::Address];
const IPV6: &[Level] = &[Level::Address, Level::Ipv6Prefix56, Level::Ipv6Prefix48];

/// The most ranges one connection is in: an IPv6 address's.
pub(crate) const MOST_RANGES: usize = IPV6.len();

/// One range: where it starts, and its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Range {
    start: IpAddr,
    level: Level,
}

impl Range {
    /// Every range `address` is in, narrowest first. An IPv4 address
    /// written as IPv6 is the IPv4 address.
    pub fn of(address: IpAddr) -> impl Iterator<Item = Range> {
        let address = address.to_canonical();
        let levels = if address.is_ipv4() { IPV4 } else { IPV6 };
        levels.iter().map(move |&level| Range { start: start(address, level), level })
    }

    /// The widest range `address` is in.
    pub fn widest(address: IpAddr) -> Range {
        Range::of(address).last().expect("every address is in a range")
    }

    pub fn level(&self) -> Level {
        self.level
    }
}

/// Where the range of `level` that `address` is in starts.
fn start(address: IpAddr, level: Level) -> IpAddr {
    match address {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from_bits(v6.to_bits() & (u128::MAX << (128 - level.ipv6_bits())))),
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(address: &str) -> Vec<Range> {
        Range::of(address.parse().unwrap()).collect()
    }

    #[test]
    fn an_ipv6_address_is_in_its_64_its_56_and_its_48() {
        let here = ranges("2001:db8:1:2::1");
        assert_eq!(here.len(), 3);
        assert_eq!(here, ranges("2001:db8:1:2:ffff:ffff:ffff:ffff"), "one /64");
        let next_64 = ranges("2001:db8:1:3::1");
        assert_ne!(next_64[0], here[0]);
        assert_eq!(next_64[1..], here[1..], "the same /56 and /48");
        let next_56 = ranges("2001:db8:1:102::1");
        assert_ne!(next_56[1], here[1]);
        assert_eq!(next_56[2], here[2], "the same /48");
        assert_ne!(ranges("2001:db8:2::1")[2], here[2]);
        assert_eq!(Range::widest("2001:db8:1:2::1".parse().unwrap()), here[2]);
        assert_eq!(here.iter().map(Range::level).collect::<Vec<_>>(), IPV6);
    }

    #[test]
    fn an_ipv4_address_is_its_own_range_however_it_is_written() {
        assert_eq!(ranges("192.0.2.1").len(), 1);
        assert_eq!(ranges("192.0.2.1"), ranges("::ffff:192.0.2.1"));
        assert_ne!(ranges("192.0.2.1"), ranges("192.0.2.2"));
    }
}
