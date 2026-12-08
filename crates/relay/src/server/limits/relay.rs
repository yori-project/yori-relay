//! What a relay takes in all: its
//! connections at once, the new ones it starts a second, the refusals it
//! tells at once, the ranges it remembers, and when it is nearly full and
//! what one range's fair share of it is then. Every number but its
//! connections defaults in proportion to them, so a relay sized for a
//! bigger machine by its connections alone gets the rest in proportion,
//! and nothing assumes the default; a small relay still lets one address
//! do all its own limits let it, and tells a few refusals at once.

use crate::server::addresses::TELLING_AT_ONCE;
use crate::server::bucket::Rate;
use crate::server::range::MOST_RANGES;
use anyhow::{Result, bail};
use serde::Deserialize;
use std::num::NonZeroU32;

/// The connections a relay takes at once when its limits file doesn't
/// say. Each holds at most about a MiB at the relay (what its QUIC and
/// its queues keep for packets waiting), so these are at most about a GiB
/// together, and a relay for the people one knows never comes near.
const CONNECTIONS: NonZeroU32 = NonZeroU32::new(1024).unwrap();

/// The ranges a relay remembers for each of its connections when its
/// limits file doesn't say: room for every range its connections are in
/// (at most [`MOST_RANGES`] each) many times over, for the ranges that
/// started connections lately and hold none now.
const RANGES_FOR_EACH_CONNECTION: u32 = 64;

/// The fewest slots a range's fair share of a pool is, whatever the
/// relay's size: so a range holding one (one machine's honest attempt) is
/// never at its share, and keeps its protection.
const POOL_SHARE_AT_LEAST: usize = 2;

/// The fewest refusals a relay tells at once when its limits file doesn't
/// say: two ranges' worth.
const TELLING_AT_LEAST: u32 = 2 * TELLING_AT_ONCE;

/// What the relay takes in all. What is left out is in proportion to
/// `connections`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RelayLimits {
    /// Its connections at once, from anyone, proved or not: past it a new
    /// one is turned away, and those there go on.
    pub connections: NonZeroU32,
    /// The new connections it starts each second, from everyone, taken or
    /// told they are turned away (each is a TLS handshake): a quarter of
    /// its connections when left out, and no fewer than one address may
    /// start (its `[address]` limits).
    pub handshakes_per_second: Option<NonZeroU32>,
    /// The new connections it starts at once after a quiet time: as many
    /// as its connections when left out, so all of them come back at once
    /// after a restart, and no fewer than one address may start at once.
    pub handshake_burst: Option<NonZeroU32>,
    /// Its unproved connections, at once, from everyone: a
    /// quarter of its connections when left out, and no fewer than one
    /// address may have unproved. Past it a new one makes room fairly, or
    /// is turned away.
    pub unproved: Option<NonZeroU32>,
    /// The connections over TCP it tells at once that they are turned
    /// away: a sixteenth of its connections when left out, and at least
    /// 4.
    pub telling: Option<NonZeroU32>,
    /// The ranges it remembers at once, those with connections there and
    /// those that started one lately: past it, a connection from a range
    /// it doesn't remember is turned away. 64 for each of its connections
    /// when left out, and never fewer than 3.
    pub ranges: Option<NonZeroU32>,
    /// From how full it is nearly full, as a percent of its connections:
    /// from then on a range that holds its fair share takes no more.
    pub nearly_full_percent: u8,
    /// How many fair shares its connections are counted as: one range's
    /// is its connections divided by this.
    pub fair_shares: NonZeroU32,
}

impl Default for RelayLimits {
    fn default() -> Self {
        RelayLimits {
            connections: CONNECTIONS,
            handshakes_per_second: None,
            handshake_burst: None,
            unproved: None,
            telling: None,
            ranges: None,
            nearly_full_percent: 75,
            fair_shares: NonZeroU32::new(16).unwrap(),
        }
    }
}

impl RelayLimits {
    /// The rate the relay's new connections are counted at, never below
    /// `one_address`'s when the file leaves it out.
    pub(crate) fn handshakes(&self, one_address: Rate) -> Rate {
        let or_part = |set: Option<NonZeroU32>, parts: u32, least: f64| {
            set.map_or_else(|| f64::from(self.part(parts, 1)).max(least), |set| set.get().into())
        };
        Rate {
            per_second: or_part(self.handshakes_per_second, 4, one_address.per_second),
            burst: or_part(self.handshake_burst, 1, one_address.burst),
        }
    }

    /// How many connections may wait to prove a key at once, never below
    /// `one_address`'s when the file leaves it out.
    pub(crate) fn unproved(&self, one_address: u32) -> usize {
        self.unproved.map_or(self.part(4, one_address), NonZeroU32::get) as usize
    }

    /// How many connections it tells at once that they are turned away.
    pub(crate) fn telling(&self) -> usize {
        self.telling.map_or(self.part(16, TELLING_AT_LEAST), NonZeroU32::get) as usize
    }

    /// How many ranges it remembers at once.
    pub(crate) fn ranges(&self) -> usize {
        let derived = self.connections.get().saturating_mul(RANGES_FOR_EACH_CONNECTION);
        self.ranges.map_or(derived, NonZeroU32::get) as usize
    }

    /// How many connections make it nearly full.
    pub(crate) fn nearly_full(&self) -> u32 {
        let nearly = u64::from(self.connections.get()) * u64::from(self.nearly_full_percent) / 100;
        (nearly as u32).max(1)
    }

    /// One range's fair share of its connections: what a range may hold
    /// and still take more while it is nearly full.
    pub(crate) fn fair_share(&self) -> u32 {
        self.part(self.fair_shares.get(), 1)
    }

    /// A range's fair share of a pool of `pool` slots: the pool divided
    /// by `fair_shares`, and never fewer than [`POOL_SHARE_AT_LEAST`].
    pub(crate) fn pool_share(&self, pool: usize) -> usize {
        (pool / self.fair_shares.get() as usize).max(POOL_SHARE_AT_LEAST)
    }

    /// Its connections divided by `parts`, and at least `least`.
    fn part(&self, parts: u32, least: u32) -> u32 {
        (self.connections.get() / parts).max(least)
    }

    /// Why these limits can't be used, if they can't.
    pub(super) fn check(&self) -> Result<()> {
        if !(1..=100).contains(&self.nearly_full_percent) {
            bail!("`nearly_full_percent` is from 1 to 100");
        }
        let fewest = self.connections.get().saturating_mul(MOST_RANGES as u32);
        if self.ranges.is_some_and(|ranges| ranges.get() < fewest) {
            bail!(
                "`ranges` is at least {MOST_RANGES} for each of the relay's connections ({fewest}), so every range a \
                 connection is in is remembered"
            );
        }
        Ok(())
    }
}
