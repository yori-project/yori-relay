//! What each range of addresses is using of a relay, counted against its
//! limits: its unproved connections, those that proved a key, the new
//! connections it started against its rate, the refusals it is being told, and
//! what it drew lately on the relay's own rate. A connection counts in every
//! range it is in ([`super::range`]): keys cost nothing to make, so these bound
//! what one network can take whatever keys it proves or addresses of its
//! own it uses.
//!
//! What may be decided is asked without changing anything, so an arrival
//! turned away leaves nothing behind: a range is remembered only once a
//! connection from it is taken ([`Addresses::arrive`]), or, for one turned
//! away, only its widest, while it is told why. At most `[relay] ranges`
//! are remembered. One that comes to hold nothing is put in a queue by
//! when it can be forgotten (once its rates are owed nothing), and is
//! forgotten then ([`Addresses::sweep`]): no range is looked at before it
//! is due, so forgetting costs each range a step or two, however many
//! are remembered.
//!
//! It is part of the relay's admission ([`super::admission`]), under its
//! lock, never the one relayed packets take.

#[cfg(test)]
mod tests;

use super::bucket::{Bucket, Rate, take_one};
use super::limits::Limits;
use super::range::Range;
use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use std::time::Instant;

/// How many refusals one range (an address's widest) is told at once.
/// Telling one is a TLS handshake and an answer, so a range past its
/// limits never has the relay spend more on it than this at once.
pub(crate) const TELLING_AT_ONCE: u32 = 2;

/// How often one range is told a refusal: on top of its handshakes, whose
/// rate it may be past, so a machine turned away for coming too fast is
/// still told why now and then, and the relay's handshakes for one range
/// stay bounded.
const TOLD: Rate = Rate { per_second: 2.0, burst: 4.0 };

/// What every range remembered is using.
#[derive(Default)]
pub(crate) struct Addresses {
    used: HashMap<Range, Used>,
    /// The ranges that hold nothing, by when each may be forgotten.
    forgettable: BTreeSet<(Instant, Range)>,
}

/// Which of its connections a range counts a connection among.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// Those that haven't proved a key yet.
    Unproved,
    /// Those that proved one.
    Proved,
}

/// One range's use.
#[derive(Default)]
struct Used {
    unproved: u32,
    proved: u32,
    telling: u32,
    /// Its new connections taken, once one was.
    handshakes: Option<Bucket>,
    /// Its refusals told, once one was.
    told: Option<Bucket>,
    /// What it drew on the relay's own rate, at its share of it, once it
    /// drew.
    drawn: Option<Bucket>,
    /// When it may be forgotten, while it holds nothing.
    forget_at: Option<Instant>,
}

impl Addresses {
    /// Whether every range `address` is in has room in its rate for one
    /// more new connection: one not remembered has.
    pub fn rates_have_room(&mut self, address: IpAddr, limits: &Limits, now: Instant) -> bool {
        Range::of(address).all(|range| {
            let rate = limits.range(range.level()).handshakes;
            self.used.get_mut(&range).is_none_or(|used| has_one(used.handshakes.as_mut(), rate, now))
        })
    }

    /// Whether every range `address` is in may have one more unproved
    /// connection.
    pub fn unproved_has_room(&self, address: IpAddr, limits: &Limits) -> bool {
        Range::of(address).all(|range| self.count(range, Held::Unproved) < limits.range(range.level()).unproved)
    }

    /// Whether a range `address` is in holds `share` connections or more
    /// (unproved connections, and those that proved a key).
    pub fn holds_its_share(&self, address: IpAddr, share: u32) -> bool {
        Range::of(address).any(|range| self.held(range) >= share)
    }

    /// Whether a range `address` is in holds more than `share`
    /// connections.
    pub fn over_its_share(&self, address: IpAddr, share: u32) -> bool {
        Range::of(address).any(|range| self.held(range) > share)
    }

    /// Whether every range `address` is in can be remembered within
    /// `most` ranges.
    pub fn can_remember(&self, address: IpAddr, most: usize) -> bool {
        let new = Range::of(address).filter(|range| !self.used.contains_key(range)).count();
        self.used.len() + new <= most
    }

    /// A new connection from `address` is taken: remember every range it
    /// is in, count it as unproved in each, and take one from each one's
    /// rate. Only after [`Addresses::can_remember`] said so.
    pub fn arrive(&mut self, address: IpAddr, limits: &Limits, now: Instant) {
        for range in Range::of(address) {
            let rate = limits.range(range.level()).handshakes;
            let used = self.holding(range);
            used.unproved += 1;
            take_one(&mut used.handshakes, rate, now);
        }
    }

    /// The unproved connection from `address` proved a key: it
    /// counts among the proved in every range it is in, unless one has as
    /// many as it may (and then nothing changes).
    pub fn prove(&mut self, address: IpAddr, limits: &Limits) -> bool {
        if !self.has_room_to_prove(address, None, limits) {
            return false;
        }
        for range in Range::of(address) {
            let used = self.remembered(range);
            used.unproved -= 1;
            used.proved += 1;
        }
        true
    }

    /// Whether every range `address` is in has room for one more proved
    /// connection, once a proved one from `freeing` (if any) has gone.
    pub fn has_room_to_prove(&self, address: IpAddr, freeing: Option<IpAddr>, limits: &Limits) -> bool {
        let freed: Vec<Range> = freeing.map(|freeing| Range::of(freeing).collect()).unwrap_or_default();
        Range::of(address).all(|range| {
            let proved = self.count(range, Held::Proved) - u32::from(freed.contains(&range));
            proved < limits.range(range.level()).proved
        })
    }

    /// A connection from `address`, `held` among its ranges', is gone at
    /// `now`.
    pub fn leave(&mut self, address: IpAddr, held: Held, now: Instant) {
        for range in Range::of(address) {
            let used = self.remembered(range);
            let count = if held == Held::Unproved { &mut used.unproved } else { &mut used.proved };
            *count -= 1;
            self.settle(range, now);
        }
    }

    /// Whether the widest range `address` is in may be told one more
    /// refusal now: remembered, or with room to remember it within
    /// `most`, and told fewer at once, and lately, than it may.
    pub fn may_tell(&mut self, address: IpAddr, most: usize, now: Instant) -> bool {
        let widest = Range::widest(address);
        match self.used.get_mut(&widest) {
            Some(used) => used.telling < TELLING_AT_ONCE && has_one(used.told.as_mut(), TOLD, now),
            None => self.used.len() < most,
        }
    }

    /// Hold a slot among the refusals told to the widest range `address`
    /// is in, remembering it: only after [`Addresses::may_tell`] said so.
    pub fn hold_telling(&mut self, address: IpAddr, now: Instant) {
        let used = self.holding(Range::widest(address));
        take_one(&mut used.told, TOLD, now);
        used.telling += 1;
    }

    /// A refusal told to the widest range `address` is in is over at
    /// `now`.
    pub fn release_telling(&mut self, address: IpAddr, now: Instant) {
        let widest = Range::widest(address);
        self.remembered(widest).telling -= 1;
        self.settle(widest, now);
    }

    /// Whether `widest` hasn't drawn more than its `share` of the relay's
    /// rate lately: one not remembered hasn't.
    pub fn within_share(&mut self, widest: Range, share: Rate, now: Instant) -> bool {
        self.used.get_mut(&widest).is_none_or(|used| has_one(used.drawn.as_mut(), share, now))
    }

    /// `widest`, which is remembered, drew one on the relay's rate: counted
    /// at its `share`, into debt when past it.
    pub fn draw(&mut self, widest: Range, share: Rate, now: Instant) {
        let drawn = self.remembered(widest).drawn.get_or_insert_with(|| Bucket::full(share, now));
        drawn.take(1.0, share, now);
    }

    /// Look at the ranges due to be forgotten by `now`, at most `most`:
    /// forget each whose rates are owed nothing at `limits`, and put each
    /// that still is back in the queue for when it won't be. One that
    /// comes back later finds what it would have had anyway.
    pub fn sweep(&mut self, limits: &Limits, now: Instant, most: usize) {
        let share = limits.handshake_share();
        for _ in 0..most {
            let Some(&(at, range)) = self.forgettable.first().filter(|(at, _)| *at <= now) else { return };
            self.forgettable.remove(&(at, range));
            let used = self.used.get_mut(&range).expect("a range in the queue is remembered");
            used.forget_at = None;
            let rate = limits.range(range.level()).handshakes;
            match used.owed_until(rate, share, now) {
                Some(until) => {
                    used.forget_at = Some(until);
                    self.forgettable.insert((until, range));
                }
                None => drop(self.used.remove(&range)),
            }
        }
    }

    /// How many ranges are remembered.
    pub fn len(&self) -> usize {
        self.used.len()
    }

    /// How many connections `range` holds, unproved or proved.
    fn held(&self, range: Range) -> u32 {
        self.count(range, Held::Unproved) + self.count(range, Held::Proved)
    }

    /// What `range` holds of `held`: none, when it isn't remembered.
    fn count(&self, range: Range, held: Held) -> u32 {
        self.used.get(&range).map_or(0, |used| if held == Held::Unproved { used.unproved } else { used.proved })
    }

    /// The use of `range`, remembered now if it wasn't.
    fn remembered(&mut self, range: Range) -> &mut Used {
        self.used.entry(range).or_default()
    }

    /// The use of `range`, which is to hold something: remembered now if
    /// it wasn't, and out of the queue to be forgotten if it was in it.
    fn holding(&mut self, range: Range) -> &mut Used {
        let used = self.used.entry(range).or_default();
        if let Some(at) = used.forget_at.take() {
            self.forgettable.remove(&(at, range));
        }
        used
    }

    /// `range` gave something back at `now`: if it holds nothing now, it is
    /// due to be looked at, and forgotten once its rates are owed nothing.
    fn settle(&mut self, range: Range, now: Instant) {
        let used = self.remembered(range);
        if used.unproved + used.proved + used.telling == 0 && used.forget_at.is_none() {
            used.forget_at = Some(now);
            self.forgettable.insert((now, range));
        }
    }
}

impl Used {
    /// Until when, if ever, it is owed something by its rates at `now`:
    /// none once every bucket it has is full again.
    fn owed_until(&self, handshakes: Rate, share: Rate, now: Instant) -> Option<Instant> {
        let full = [(self.handshakes, handshakes), (self.told, TOLD), (self.drawn, share)];
        let until = full.into_iter().filter_map(|(bucket, rate)| Some(bucket?.full_at(rate))).max()?;
        (until > now).then_some(until)
    }
}

/// Whether `bucket` (full at `rate` when there is none) has one now.
fn has_one(bucket: Option<&mut Bucket>, rate: Rate, now: Instant) -> bool {
    bucket.is_none_or(|bucket| bucket.holds(1.0, rate, now))
}
