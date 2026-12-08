//! Who a relay lets in, and what each connection it let in holds: every
//! decision about a new connection is made here, at once, under one lock, so
//! two arriving together (over QUIC and over TCP) are never both let in past a
//! limit.
//!
//! A new connection is asked, in this order, without anything changing:
//! whether each range it is in has room in its rate; whether there is
//! room for it (the relay's connections and its unproved connections,
//! making room fairly when either is full, the fair share of each of its
//! ranges once the relay is nearly full, and its ranges' unproved);
//! whether its ranges can be remembered; and whether the relay's own rate
//! has room for it, shared fairly when it runs low. Only one that passes
//! all of them changes anything: it ends what it made room by ending, if
//! anything, is remembered in its ranges, and takes from their rates and
//! the relay's. One turned away over TCP is told so, under the same lock,
//! only if the refusals told have room for it
//! ([`AdmissionSlot::take_or_tell`]), and again only once everything
//! telling it needs has been asked. So the relay's rate counts the TLS
//! handshakes it does (those taken, and the refusals it tells), and only a
//! connection taken or a refusal told spends any rate or is remembered.
//!
//! A connection that proved a key keeps its slot while its place is
//! quiet, so a quiet place counts among the
//! relay's connections and its ranges' proved as its holder did. Room is
//! made by ending an unproved connection that lost its protection, or,
//! when the relay's connections alone are full, the place quiet longest
//! of a range over its fair share: a machine that
//! moved gets back to its place while a flood of quiet places fills the
//! relay.

mod limit;
mod slot;
#[cfg(test)]
mod tests;

pub(crate) use limit::Limit;
pub(crate) use slot::{AdmissionSlot, Refusal, TellingSlot};

use super::addresses::{Addresses, Held};
use super::bucket::Bucket;
use super::fair_pool::{Entry, FairPool};
use super::limits::Limits;
use super::range::{MOST_RANGES, Range};
use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

/// How long an unproved connection is never ended to make room for
/// another, while its range holds less than its fair share of
/// the unproved: a few round trips, in which an honest machine finishes
/// its handshake and its proof. A range at its share or over loses this
/// protection to any newcomer from a range with fewer unproved.
const UNPROVED_AT_LEAST: Duration = Duration::from_secs(2);

/// How many more a range at its share of the unproved must hold than a
/// newcomer's range to lose its protection to it: one, so to any range
/// with fewer unproved. The unproved bound rests on it: keeping a newcomer
/// out takes ranges each holding just under their share.
const UNPROVED_LEAD: NonZeroUsize = NonZeroUsize::new(1).unwrap();

/// Below what part of its burst the relay's rate runs low: from then on a
/// range that drew more than its share lately is turned away first.
const LOW: f64 = 0.25;

/// How many times a sweep may look at one range: once when it comes to
/// hold nothing, and once more if its rates were still owed then.
const LOOKS_PER_RANGE: usize = 2;

/// The headroom a sweep has over what the relay's rate could have
/// remembered since the last one, to catch up after a burst.
const SWEPT_AHEAD: usize = 2;

/// The fewest ranges one sweep may look at.
const SWEPT_AT_LEAST: usize = 1024;

/// What the relay has let in, and what it counts arrivals against.
pub(crate) struct Admission {
    /// Every connection there now, proved or not.
    connections: u32,
    /// The relay's new connections, counted against its rate.
    handshakes: Option<Bucket>,
    ranges: Addresses,
    /// Its unproved connections, by their widest range.
    unproved: FairPool<Range>,
    held: HashMap<Entry, Holding>,
    /// Its quiet places, by when their holders were last heard: the
    /// longest quiet first.
    quiet: BTreeSet<(Instant, Entry)>,
    made: Entry,
    turned_away: TurnedAwayUnproved,
    /// Quiet places ended to make room so far.
    quiet_ended: u64,
}

/// The unproved connections turned away so far. Each is counted once,
/// here, by whatever gives its slot back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TurnedAwayUnproved {
    /// Ended to make room for another.
    pub ended: u64,
    /// Let in and gone before proving a key: their handshake failed or ran
    /// out of time, or their proof was refused.
    pub gone_unproved: u64,
}

/// What a relay's admission counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AdmissionCounts {
    /// Ranges of addresses remembered now.
    pub ranges: usize,
    /// The unproved connections turned away so far.
    pub turned_away: TurnedAwayUnproved,
    /// Quiet places ended to make room so far.
    pub quiet_ended: u64,
}

impl Default for Admission {
    fn default() -> Self {
        Admission {
            connections: 0,
            handshakes: None,
            ranges: Addresses::default(),
            unproved: FairPool::new(UNPROVED_LEAD),
            held: HashMap::new(),
            quiet: BTreeSet::new(),
            made: 0,
            turned_away: TurnedAwayUnproved::default(),
            quiet_ended: 0,
        }
    }
}

/// What one connection let in holds.
struct Holding {
    address: IpAddr,
    held: Held,
    /// When the holder of its place was last heard, once the place went
    /// quiet.
    quiet_since: Option<Instant>,
    /// Dropped when its slot is given back, which ends it if it is still
    /// under way: so an unproved connection or a quiet place ended to make
    /// room is.
    _ending: oneshot::Sender<()>,
}

impl Admission {
    /// Let in a new connection from `address` at `now`, if every limit
    /// lets it: its entry, and what resolves when it is ended. If not, the
    /// limit that turned it away.
    pub fn arrive(&mut self, address: IpAddr, limits: &Limits, now: Instant) -> Result<(Entry, Ended), Limit> {
        let widest = Range::widest(address);
        if !self.ranges.rates_have_room(address, limits, now) {
            return Err(Limit::TooFast);
        }
        let ending = self.room_for(address, widest, limits, now)?;
        if !self.ranges.can_remember(address, limits.relay.ranges()) {
            return Err(Limit::Unremembered);
        }
        if !self.relay_has_room(widest, limits, now) {
            return Err(Limit::RelayTooFast);
        }
        if let Some(ending) = ending {
            self.end(ending, now);
        }
        self.ranges.arrive(address, limits, now);
        self.spend(widest, limits, now);
        Ok(self.hold(address, widest, now))
    }

    /// Whether there is room for a connection from `address`: what to end
    /// to make room for it, if anything must be.
    fn room_for(&self, address: IpAddr, widest: Range, limits: &Limits, now: Instant) -> Result<Option<Entry>, Limit> {
        let relay = &limits.relay;
        let ending = self.crowded(limits).map(|crowded| self.to_end(crowded, widest, limits, now)).transpose()?;
        let held = self.connections - u32::from(ending.is_some());
        if held >= relay.nearly_full() && self.ranges.holds_its_share(address, relay.fair_share()) {
            return Err(Limit::Share);
        }
        if !self.ranges.unproved_has_room(address, limits) {
            return Err(Limit::Unproved);
        }
        Ok(ending)
    }

    /// What the relay is full of, if anything: its connections, its
    /// unproved connections, or both.
    fn crowded(&self, limits: &Limits) -> Option<Crowded> {
        let full = self.connections >= limits.relay.connections.get();
        match (full, self.unproved.len() >= limits.relay_unproved()) {
            (false, false) => None,
            (true, false) => Some(Crowded::Connections),
            (false, true) => Some(Crowded::Unproved),
            (true, true) => Some(Crowded::Both),
        }
    }

    /// What to end to make room for a newcomer from `widest` at a relay
    /// `crowded` so: an unproved connection that lost its protection to
    /// it; or, when only the relay's connections are full, the place quiet
    /// longest of a range over its fair share. Ending a quiet place frees
    /// no room among the unproved.
    fn to_end(&self, crowded: Crowded, widest: Range, limits: &Limits, now: Instant) -> Result<Entry, Limit> {
        if let Some(unproved) = self.unproved.to_end(&widest, now, limits.unproved_share()) {
            return Ok(unproved);
        }
        match crowded {
            Crowded::Unproved => Err(Limit::RelayUnproved),
            Crowded::Both => Err(Limit::Connections),
            Crowded::Connections => self.quiet_over_share(limits).ok_or(Limit::Connections),
        }
    }

    /// The place quiet longest of those in a range over its fair share.
    fn quiet_over_share(&self, limits: &Limits) -> Option<Entry> {
        let share = limits.relay.fair_share();
        let over = |entry: &Entry| {
            self.held.get(entry).is_some_and(|holding| self.ranges.over_its_share(holding.address, share))
        };
        self.quiet.iter().map(|&(_, entry)| entry).find(over)
    }

    /// Whether the relay's rate has room for one more handshake for
    /// `widest`: any room, while it holds more than [`LOW`] of its burst;
    /// after, only for a range within its share.
    fn relay_has_room(&mut self, widest: Range, limits: &Limits, now: Instant) -> bool {
        let rate = limits.relay_handshakes();
        let bucket = self.handshakes.get_or_insert_with(|| Bucket::full(rate, now));
        if !bucket.holds(1.0, rate, now) {
            return false;
        }
        bucket.holds(rate.burst * LOW, rate, now) || self.ranges.within_share(widest, limits.handshake_share(), now)
    }

    /// Take one handshake from the relay's rate, drawn by `widest`, which
    /// is remembered.
    fn spend(&mut self, widest: Range, limits: &Limits, now: Instant) {
        let rate = limits.relay_handshakes();
        self.handshakes.get_or_insert_with(|| Bucket::full(rate, now)).take(1.0, rate, now);
        self.ranges.draw(widest, limits.handshake_share(), now);
    }

    fn hold(&mut self, address: IpAddr, widest: Range, now: Instant) -> (Entry, Ended) {
        self.made += 1;
        let (ending, ended) = oneshot::channel();
        self.held.insert(self.made, Holding { address, held: Held::Unproved, quiet_since: None, _ending: ending });
        self.unproved.insert(self.made, widest, now + UNPROVED_AT_LEAST);
        self.connections += 1;
        (self.made, Ended(ended))
    }

    /// The unproved connection `entry` proved a key: it counts among its
    /// ranges' proved from now on, unless one has as many as it may, or
    /// it was ended meanwhile to make room for another.
    pub fn prove(&mut self, entry: Entry, limits: &Limits) -> Proof {
        let Some(holding) = self.held.get_mut(&entry) else { return Proof::Ended };
        if holding.held == Held::Unproved && !self.ranges.prove(holding.address, limits) {
            return Proof::RangeFull;
        }
        holding.held = Held::Proved;
        self.unproved.remove(entry);
        Proof::Proved
    }

    /// The unproved connection `entry` takes over the place the proved
    /// connection `old` holds: as [`Admission::prove`], but where a range
    /// it is in has as many proved as it may and holds `old` too, it takes
    /// `old`'s slot there, which `old` gives back now, its place being
    /// `entry`'s (#243). Never anyone else's: a range full of others is
    /// full still.
    pub fn prove_in_place_of(&mut self, entry: Entry, old: Entry, limits: &Limits, now: Instant) -> Proof {
        let Some(holding) = self.held.get(&entry) else { return Proof::Ended };
        let freeing = self.held.get(&old).filter(|old| old.held == Held::Proved).map(|old| old.address);
        if holding.held == Held::Unproved && !self.ranges.has_room_to_prove(holding.address, freeing, limits) {
            return Proof::RangeFull;
        }
        if freeing.is_some() && !self.ranges.has_room_to_prove(holding.address, None, limits) {
            self.give_back(old, now);
        }
        self.prove(entry, limits)
    }

    /// The place the proved connection `entry` holds went quiet, its
    /// holder last heard `since`: it may be ended to make room from now on.
    pub fn go_quiet(&mut self, entry: Entry, since: Instant) {
        let Some(holding) = self.held.get_mut(&entry).filter(|holding| holding.held == Held::Proved) else { return };
        holding.quiet_since = Some(since);
        self.quiet.insert((since, entry));
    }

    /// The connection `entry` is gone at `now`: give back its slot, if it
    /// still holds it (not once it was ended to make room), counting it as
    /// gone unproved if it was unproved.
    pub fn leave(&mut self, entry: Entry, now: Instant) {
        if self.give_back(entry, now) == Some(Held::Unproved) {
            self.turned_away.gone_unproved += 1;
        }
    }

    /// End `entry`, an unproved connection or a quiet place, at `now` to
    /// make room for another, counting it as what it was.
    fn end(&mut self, entry: Entry, now: Instant) {
        match self.give_back(entry, now) {
            Some(Held::Unproved) => self.turned_away.ended += 1,
            Some(Held::Proved) => self.quiet_ended += 1,
            None => {}
        }
    }

    /// Give back the slot `entry` holds at `now`, if it still holds it:
    /// what it was held as.
    fn give_back(&mut self, entry: Entry, now: Instant) -> Option<Held> {
        let holding = self.held.remove(&entry)?;
        self.connections -= 1;
        self.unproved.remove(entry);
        if let Some(since) = holding.quiet_since {
            self.quiet.remove(&(since, entry));
        }
        self.ranges.leave(holding.address, holding.held, now);
        Some(holding.held)
    }

    /// Hold a slot for telling a connection from `address` that it was
    /// turned away, if its widest range may be told one more now and the
    /// relay's rate has room for the handshake that telling is: both asked
    /// first, and only then the slot held and the rate spent.
    pub fn tell(&mut self, address: IpAddr, limits: &Limits, now: Instant) -> bool {
        let widest = Range::widest(address);
        if !self.ranges.may_tell(address, limits.relay.ranges(), now) || !self.relay_has_room(widest, limits, now) {
            return false;
        }
        self.ranges.hold_telling(address, now);
        self.spend(widest, limits, now);
        true
    }

    /// What it counts.
    pub fn counts(&self) -> AdmissionCounts {
        AdmissionCounts { ranges: self.ranges.len(), turned_away: self.turned_away, quiet_ended: self.quiet_ended }
    }

    /// Forget the ranges due to be forgotten by `now`, `every` being the
    /// time since the last sweep: at most what the relay's rate could have
    /// remembered meanwhile (at most [`MOST_RANGES`] a handshake), each
    /// looked at [`LOOKS_PER_RANGE`] times, with [`SWEPT_AHEAD`] of
    /// headroom; so forgetting keeps up with remembering at any size, and
    /// each sweep's work is bounded by the relay's own rate.
    pub fn sweep(&mut self, limits: &Limits, now: Instant, every: Duration) {
        let remembered = limits.relay_handshakes().per_second * every.as_secs_f64() * MOST_RANGES as f64;
        let most = (remembered.ceil() as usize * LOOKS_PER_RANGE * SWEPT_AHEAD).max(SWEPT_AT_LEAST);
        self.ranges.sweep(limits, now, most);
    }
}

/// What became of an unproved connection's proof of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Proof {
    /// It counts among the proved from now on.
    Proved,
    /// A range it is in has as many proved as it may.
    RangeFull,
    /// It was ended to make room for another before its proof came.
    Ended,
}

/// What a relay is full of.
#[derive(Clone, Copy)]
enum Crowded {
    Connections,
    Unproved,
    Both,
}

/// Resolves once a connection's slot is given back while it is still
/// under way: it was ended to make room for another.
pub(crate) struct Ended(oneshot::Receiver<()>);

impl Future for Ended {
    type Output = ();

    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        std::pin::Pin::new(&mut self.0).poll(cx).map(|_| ())
    }
}
