//! A pool of a bounded number of entries shared fairly between keys: the
//! unproved connections, and the refusals being told over TCP, each keyed by
//! the widest range it comes from. When it is full, one for a key holding fewer
//! makes room by ending an entry of a key holding more: of the keys holding the
//! most, the one whose entry is soonest no longer protected, then the next
//! most, and so on. An entry is protected until a time its holder gives
//! (so an honest one finishes what it came for), unless its key holds its
//! fair share of the pool or more, and holds the pool's lead over the
//! newcomer's: then any of its entries may be ended at any age, so keys
//! that cycle their entries before they lose their protection still give
//! way. The lead is each pool's own: with one, a key at its share gives
//! way to any holding fewer; with two, never only for two keys to change
//! places.
//!
//! Kept as entries come and go, so choosing one to end looks at one key
//! for each count held, never at every entry.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::Hash;
use std::num::NonZeroUsize;
use std::time::Instant;

/// An entry's name: given by whoever holds the pool, once each.
pub(crate) type Entry = u64;

/// The pool.
pub(crate) struct FairPool<K> {
    /// How many more entries a key at its share must hold than a
    /// newcomer's to lose its protection to it.
    lead: NonZeroUsize,
    keys: HashMap<Entry, (K, Instant)>,
    /// Each key's entries, by when each stops being protected.
    by_key: HashMap<K, BTreeSet<(Instant, Entry)>>,
    /// The keys holding each count of entries, by when their first entry
    /// stops being protected.
    by_count: BTreeMap<usize, BTreeSet<(Instant, K)>>,
}

impl<K: Copy + Eq + Hash + Ord> FairPool<K> {
    /// An empty pool, where a key at its share loses its protection to a
    /// newcomer it holds at least `lead` more than.
    pub fn new(lead: NonZeroUsize) -> FairPool<K> {
        FairPool { lead, keys: HashMap::new(), by_key: HashMap::new(), by_count: BTreeMap::new() }
    }

    /// How many entries it holds.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// How many entries `key` holds.
    fn count(&self, key: &K) -> usize {
        self.by_key.get(key).map_or(0, BTreeSet::len)
    }

    /// Hold `entry`, of `key`, protected until `until`.
    pub fn insert(&mut self, entry: Entry, key: K, until: Instant) {
        self.unindex(key);
        self.by_key.entry(key).or_default().insert((until, entry));
        self.keys.insert(entry, (key, until));
        self.index(key);
    }

    /// Protect `entry`, if it is held, until `until` instead.
    pub fn protect(&mut self, entry: Entry, until: Instant) {
        let Some(&(key, _)) = self.keys.get(&entry) else { return };
        self.remove(entry);
        self.insert(entry, key, until);
    }

    /// Let `entry` go: whether it was held.
    pub fn remove(&mut self, entry: Entry) -> bool {
        let Some((key, until)) = self.keys.remove(&entry) else { return false };
        self.unindex(key);
        let entries = self.by_key.get_mut(&key).expect("a key held is indexed");
        entries.remove(&(until, entry));
        if entries.is_empty() {
            self.by_key.remove(&key);
        }
        self.index(key);
        true
    }

    /// The entry to end at `now` to make room for one of `key`, whose fair
    /// share of the pool is `share`: walking the keys from those holding
    /// the most down to those holding one more than `key`, the first
    /// entry no longer protected, or, of a key holding `share` or more and
    /// at least the pool's lead more than `key`, its first whatever its
    /// protection.
    pub fn to_end(&self, key: &K, now: Instant, share: usize) -> Option<Entry> {
        let holding = self.count(key);
        for (&count, keys) in self.by_count.iter().rev() {
            if count <= holding {
                return None;
            }
            let &(until, first) = keys.first().expect("a count held has a key");
            let over_its_share = count >= share && count >= holding + self.lead.get();
            if over_its_share || until <= now {
                return self.by_key[&first].first().map(|&(_, entry)| entry);
            }
        }
        None
    }

    /// Take `key` out of the count index.
    fn unindex(&mut self, key: K) {
        let Some(entries) = self.by_key.get(&key) else { return };
        let (count, until) = (entries.len(), entries.first().expect("a key held has an entry").0);
        let keys = self.by_count.get_mut(&count).expect("a key held is counted");
        keys.remove(&(until, key));
        if keys.is_empty() {
            self.by_count.remove(&count);
        }
    }

    /// Put `key` into the count index as it is now.
    fn index(&mut self, key: K) {
        let Some(entries) = self.by_key.get(&key) else { return };
        let until = entries.first().expect("a key held has an entry").0;
        self.by_count.entry(entries.len()).or_default().insert((until, key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const SECOND: Duration = Duration::from_secs(1);
    const NO_SHARE: usize = usize::MAX;

    #[test]
    fn one_holding_fewer_ends_the_first_unprotected_entry_of_a_key_holding_more() {
        let (mut pool, start) = (FairPool::new(NonZeroUsize::MIN), Instant::now());
        // 'a' and 'c' hold one each, 'b' two, all protected for a second.
        for (entry, key) in [(1, 'a'), (2, 'b'), (3, 'c'), (4, 'b')] {
            pool.insert(entry, key, start + SECOND + Duration::from_millis(entry));
        }
        let later = start + 2 * SECOND;
        assert_eq!((pool.len(), pool.count(&'b')), (4, 2));
        assert_eq!(pool.to_end(&'z', later, NO_SHARE), Some(2));
        assert_eq!(pool.to_end(&'a', later, NO_SHARE), Some(2));
        assert_eq!(pool.to_end(&'b', later, NO_SHARE), None, "holding as many as any");
        assert!(pool.remove(2) && !pool.remove(2));
        assert_eq!(pool.to_end(&'z', later, NO_SHARE), Some(1));
        assert_eq!(pool.to_end(&'a', later, NO_SHARE), None);
        // Nothing while every entry is protected.
        assert_eq!(pool.to_end(&'z', start, NO_SHARE), None);
    }

    #[test]
    fn a_young_key_holding_the_most_shields_no_older_one_holding_fewer() {
        let (mut pool, start) = (FairPool::new(NonZeroUsize::MIN), Instant::now());
        pool.insert(1, 'a', start + SECOND);
        pool.insert(2, 'a', start + SECOND);
        pool.insert(3, 'b', start);
        assert_eq!(pool.to_end(&'z', start, NO_SHARE), Some(3));
    }

    #[test]
    fn a_key_at_its_share_or_more_gives_way_whatever_its_protection() {
        let (mut pool, start) = (FairPool::new(NonZeroUsize::MIN), Instant::now());
        for entry in 1..=3 {
            pool.insert(entry, 'a', start + SECOND);
        }
        assert_eq!(pool.to_end(&'z', start, 4), None, "under its share");
        assert_eq!(pool.to_end(&'z', start, 3), Some(1), "at its share");
    }

    #[test]
    fn a_key_at_its_share_gives_way_to_those_it_holds_the_pools_lead_over() {
        for (lead, to_one_holding_one) in [(1, Some(1)), (2, None)] {
            let (mut pool, start) = (FairPool::new(NonZeroUsize::new(lead).unwrap()), Instant::now());
            for entry in 1..=2 {
                pool.insert(entry, 'a', start + SECOND);
            }
            pool.insert(3, 'b', start + SECOND);
            // 'a' holds two, at its share: a key holding none ends one; one
            // holding one does with a lead of one, and with a lead of two
            // would only change places with it, so doesn't.
            assert_eq!(pool.to_end(&'z', start, 2), Some(1));
            assert_eq!(pool.to_end(&'b', start, 2), to_one_holding_one, "a lead of {lead}");
        }
    }

    #[test]
    fn protecting_an_entry_again_moves_it_and_entries_let_go_are_forgotten() {
        let (mut pool, start) = (FairPool::new(NonZeroUsize::MIN), Instant::now());
        pool.insert(1, 'a', start);
        pool.insert(2, 'b', start);
        pool.protect(1, start + SECOND);
        assert_eq!(pool.to_end(&'z', start, NO_SHARE), Some(2));
        pool.protect(9, start);
        assert!(pool.remove(1) && pool.remove(2));
        assert!(pool.by_key.is_empty() && pool.by_count.is_empty() && pool.keys.is_empty());
        assert_eq!(pool.to_end(&'a', start, NO_SHARE), None);
    }
}
