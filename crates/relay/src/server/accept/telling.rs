//! The connections over TCP a relay is telling at once that they are
//! turned away. Telling one is a TLS handshake and an
//! answer, so there are at most `[relay] telling` at once, and a range is
//! told at most [`TELLING_AT_ONCE`] at once. They are one [`FairPool`] by
//! their widest range. When it is full, one from a range told fewer than
//! another makes room by ending a refusal of a range told more: first,
//! one no longer protected, whose TLS ClientHello hasn't come yet (at any
//! age) or came over a second ago; only if there is none, one of a range
//! told all it may at once, which loses its protection to a range told
//! none (never only to change places with one told one). So connections
//! that hold their refusals open without a word, from however many
//! ranges, never keep a range told fewer from being told; an honest
//! refusal under way (two machines behind one address refused together,
//! say) is never cut while one that said nothing could be instead; and
//! holding every slot with refusals that send a ClientHello and stall
//! takes a range for each.
//!
//! Room is asked of the pool before anything else is decided
//! ([`Telling::room_for`]), and made only once the refusal is sure to be
//! told ([`Telling::tell`]).

use crate::server::addresses::TELLING_AT_ONCE;
use crate::server::fair_pool::{Entry, FairPool};
use crate::server::range::Range;
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, Id, JoinSet};

/// How long a refusal whose ClientHello came is never ended for another:
/// the rest of its TLS, the machine's request and the answer take a few
/// round trips.
const TOLD_AT_LEAST: Duration = Duration::from_secs(1);

/// How many more a range told all it may must be told than a newcomer's
/// range to lose its protection to it: two, so a range told one never
/// cuts an honest refusal under way only to change places with its range.
const TELLING_LEAD: NonZeroUsize = NonZeroUsize::new(2).unwrap();

/// A share no range reaches: every refusal keeps its protection.
const NO_SHARE: usize = usize::MAX;

/// The refusals being told.
pub(super) struct Telling {
    tasks: JoinSet<()>,
    pool: FairPool<Range>,
    /// Each refusal's task, by its entry, and its entry, by its task.
    aborts: HashMap<Entry, AbortHandle>,
    entries: HashMap<Id, Entry>,
    /// Where each refusal says its ClientHello came.
    hellos: (mpsc::UnboundedSender<Entry>, mpsc::UnboundedReceiver<Entry>),
    made: Entry,
}

/// Room for one more refusal: free, or made by ending one being told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Room {
    Free,
    Ending(Entry),
}

/// What a refusal says through once its ClientHello has come.
pub(super) struct Hello {
    entry: Entry,
    to: mpsc::UnboundedSender<Entry>,
}

impl Hello {
    /// Its ClientHello came.
    pub fn came(self) {
        let _ = self.to.send(self.entry);
    }
}

impl Default for Telling {
    fn default() -> Self {
        Telling {
            tasks: JoinSet::new(),
            pool: FairPool::new(TELLING_LEAD),
            aborts: HashMap::new(),
            entries: HashMap::new(),
            hellos: mpsc::unbounded_channel(),
            made: 0,
        }
    }
}

impl Telling {
    /// Whether there is room at `now` for one more refusal to `range`,
    /// with at most `most` told at once, changing nothing: first by ending
    /// one no longer protected, and only if there is none, one of a range
    /// told all it may at once.
    pub fn room_for(&self, range: Range, most: usize, now: Instant) -> Option<Room> {
        if self.pool.len() < most {
            return Some(Room::Free);
        }
        let unprotected = self.pool.to_end(&range, now, NO_SHARE);
        unprotected.or_else(|| self.pool.to_end(&range, now, TELLING_AT_ONCE as usize)).map(Room::Ending)
    }

    /// Tell a connection from `range` it is turned away by running the
    /// refusal `refusing` makes, in the `room` [`Telling::room_for`] gave:
    /// ending the refusal it names, if it names one.
    pub fn tell<F>(&mut self, range: Range, room: Room, now: Instant, refusing: impl FnOnce(Hello) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        if let Room::Ending(ending) = room {
            self.end(ending);
        }
        self.made += 1;
        let abort = self.tasks.spawn(refusing(Hello { entry: self.made, to: self.hellos.0.clone() }));
        self.entries.insert(abort.id(), self.made);
        self.aborts.insert(self.made, abort);
        self.pool.insert(self.made, range, now);
    }

    /// End the refusal `entry` now.
    fn end(&mut self, entry: Entry) {
        self.pool.remove(entry);
        if let Some(abort) = self.aborts.remove(&entry) {
            abort.abort();
        }
    }

    /// Resolves when a refusal's ClientHello came, or its task ended,
    /// either kept track of; never while none is being told.
    pub async fn changed(&mut self) {
        tokio::select! {
            Some(entry) = self.hellos.1.recv() => self.pool.protect(entry, Instant::now() + TOLD_AT_LEAST),
            Some(joined) = self.tasks.join_next_with_id() => {
                let id = joined.map_or_else(|ended| ended.id(), |(id, ())| id);
                if let Some(entry) = self.entries.remove(&id) {
                    self.pool.remove(entry);
                    self.aborts.remove(&entry);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;

    fn range(address: &str) -> Range {
        Range::widest(address.parse().unwrap())
    }

    fn held(_: Hello) -> std::future::Pending<()> {
        std::future::pending()
    }

    /// Tell one from `range` at `now`, if there is room among `most`.
    fn tell(telling: &mut Telling, range: Range, most: usize, now: Instant) -> bool {
        let Some(room) = telling.room_for(range, most, now) else { return false };
        telling.tell(range, room, now, held);
        true
    }

    #[tokio::test]
    async fn one_that_said_nothing_is_ended_at_once_and_one_under_way_only_after_a_second() {
        let (mut telling, start) = (Telling::default(), Instant::now());
        let (a, b, c) = (range("192.0.2.1"), range("192.0.2.2"), range("192.0.2.3"));
        assert!(tell(&mut telling, a, 2, start) && tell(&mut telling, a, 2, start));
        assert!(!tell(&mut telling, a, 2, start), "no room for the range told most");
        // The first's ClientHello comes; the second says nothing.
        telling.pool.protect(1, start + TOLD_AT_LEAST);
        assert!(tell(&mut telling, b, 2, start));
        assert!(telling.aborts.contains_key(&1) && !telling.aborts.contains_key(&2), "the one that said nothing");
        telling.pool.protect(3, start + TOLD_AT_LEAST);
        // Each now told once: c, told none, ends one only once it may.
        assert!(!tell(&mut telling, c, 2, start + TOLD_AT_LEAST / 2));
        assert!(tell(&mut telling, c, 2, start + TOLD_AT_LEAST));
        assert_eq!(telling.pool.len(), 2);
    }

    #[tokio::test]
    async fn a_range_told_one_under_way_is_counted_with_it_and_ends_no_one_told_as_often() {
        let (mut telling, start) = (Telling::default(), Instant::now());
        let (r, h) = (range("192.0.2.1"), range("192.0.2.2"));
        assert!(tell(&mut telling, r, 2, start) && tell(&mut telling, h, 2, start));
        telling.pool.protect(1, start + TOLD_AT_LEAST);
        // r is told one, under way; h one, saying nothing: as often.
        assert_eq!(telling.room_for(r, 2, start), None);
    }

    #[tokio::test]
    async fn one_that_said_nothing_is_ended_before_a_range_told_all_it_may_is() {
        // 62 ranges each holding one refusal that said nothing, and one
        // range two machines behind which were refused together, both
        // under way.
        let (mut telling, start) = (Telling::default(), Instant::now());
        let pair = range("198.51.100.1");
        for entry in 1..=2 {
            telling.tell(pair, Room::Free, start, held);
            telling.pool.protect(entry, start + TOLD_AT_LEAST);
        }
        for silent in 0..62u32 {
            telling.tell(Range::widest(IpAddr::from((0xc000_0200 + silent).to_be_bytes())), Room::Free, start, held);
        }
        // A newcomer ends one that said nothing, not one of the pair.
        let Some(Room::Ending(ending)) = telling.room_for(range("203.0.113.7"), 64, start) else {
            panic!("no room was made")
        };
        assert!(ending > 2, "one of the pair under way was ended");
    }

    #[tokio::test]
    async fn a_range_told_one_never_cuts_a_pair_under_way_only_to_change_places_with_it() {
        // A pair under way, a range told one that said nothing, and 61
        // others each told one that said nothing.
        let (mut telling, start) = (Telling::default(), Instant::now());
        let (pair, told_one) = (range("198.51.100.1"), range("198.51.100.2"));
        for entry in 1..=2 {
            telling.tell(pair, Room::Free, start, held);
            telling.pool.protect(entry, start + TOLD_AT_LEAST);
        }
        telling.tell(told_one, Room::Free, start, held);
        for silent in 0..61u32 {
            telling.tell(Range::widest(IpAddr::from((0xc000_0200 + silent).to_be_bytes())), Room::Free, start, held);
        }
        // The range told one comes again: ending one of the pair would only
        // make it the range told two. No room.
        assert_eq!(telling.room_for(told_one, 64, start), None);
    }

    #[tokio::test]
    async fn a_range_told_all_it_may_loses_its_protection_when_none_said_nothing() {
        // Two ranges each told two that sent their ClientHello and stall,
        // replaced within the second they are protected for.
        let (mut telling, start) = (Telling::default(), Instant::now());
        for (entry, from) in [(1, "192.0.2.1"), (2, "192.0.2.1"), (3, "192.0.2.2"), (4, "192.0.2.2")] {
            telling.tell(range(from), Room::Free, start, held);
            telling.pool.protect(entry, start + TOLD_AT_LEAST);
        }
        assert_eq!(telling.room_for(range("198.51.100.7"), 4, start), Some(Room::Ending(1)));
        // A range told one, under way, keeps it.
        let (mut telling, newcomer) = (Telling::default(), range("198.51.100.7"));
        for (entry, from) in [(1, "192.0.2.1"), (2, "192.0.2.2")] {
            telling.tell(range(from), Room::Free, start, held);
            telling.pool.protect(entry, start + TOLD_AT_LEAST);
        }
        assert_eq!(telling.room_for(newcomer, 2, start), None);
    }

    #[tokio::test]
    async fn a_refusal_over_is_forgotten() {
        let mut telling = Telling::default();
        let now = Instant::now();
        telling.tell(range("192.0.2.1"), Room::Free, now, |hello| async move { hello.came() });
        for _ in 0..2 {
            tokio::time::timeout(Duration::from_secs(1), telling.changed()).await.unwrap();
        }
        assert!(telling.aborts.is_empty() && telling.entries.is_empty() && telling.pool.len() == 0);
    }
}
