//! What one range may use: an address,
//! an IPv6 /56 or an IPv6 /48 ([`crate::server::range`]), each with a
//! table of its own in the limits file and defaults of its own, never
//! unlimited. The defaults are what one network may hold of a relay of the
//! default size: an address or a home a quarter of it, a site or a
//! tunnel's block a half; a sixty-fourth, a thirty-second and a sixteenth
//! unproved; and new connections at a rate that lets each
//! start all it may wait for within half a second. They are what one network
//! needs, not what a relay is sized for, so a bigger relay keeps them, and
//! sets its own in its limits file.

use crate::server::bucket::Rate;
use crate::server::range::Level;
use serde::Deserialize;
use std::num::NonZeroU32;

/// What one range may use, as its table in the limits file says: what is
/// left out is its level's default ([`RangeLimits::allowed`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RangeLimits {
    /// Its connections that haven't proved a key yet, at once: past it a
    /// new one is turned away.
    pub unproved: Option<NonZeroU32>,
    /// Its connections that proved a key, at once: past it a new one's
    /// proof is refused.
    pub proved: Option<NonZeroU32>,
    /// The new connections it may start each second, whether they are
    /// taken or turned away: past it a new one is turned away.
    pub handshakes_per_second: Option<NonZeroU32>,
    /// The new connections it may start at once after a quiet time.
    pub handshake_burst: Option<NonZeroU32>,
}

/// What one range may use, every number set.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Allowed {
    pub unproved: u32,
    pub proved: u32,
    pub handshakes: Rate,
}

impl RangeLimits {
    /// What a range of `level` may use: these, and its level's default
    /// for what they leave out.
    pub(crate) fn allowed(&self, level: Level) -> Allowed {
        let [unproved, proved, per_second, burst] = defaults(level);
        let or = |set: Option<NonZeroU32>, default: u32| set.map_or(default, NonZeroU32::get);
        Allowed {
            unproved: or(self.unproved, unproved),
            proved: or(self.proved, proved),
            handshakes: Rate {
                per_second: or(self.handshakes_per_second, per_second).into(),
                burst: or(self.handshake_burst, burst).into(),
            },
        }
    }
}

/// A level's defaults: unproved, proved, new connections a second, and at
/// once.
fn defaults(level: Level) -> [u32; 4] {
    match level {
        Level::Address => [16, 256, 32, 64],
        Level::Ipv6Prefix56 => [32, 256, 64, 128],
        Level::Ipv6Prefix48 => [64, 512, 128, 256],
    }
}
