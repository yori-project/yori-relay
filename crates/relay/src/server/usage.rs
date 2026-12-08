//! What each device key is using of a relay, counted against its limits: its
//! connections, and the bytes it sends. Every relayed packet takes this lock,
//! so nothing here walks anything that grows: who is let in, and what each
//! range of addresses uses, is apart ([`super::admission`]). A key past its
//! connections is refused at its proof; bytes past their rate are waited for.
//! Nothing here ends a connection that is there.

use super::bucket::{Bucket, Rate};
use super::limits::KeyLimits;
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use yori_relay_protocol::key::Key;

/// What every key with something to count is using.
#[derive(Default)]
pub(crate) struct Usage {
    keys: HashMap<Key, Used>,
}

/// One key's use: its connections now, and the bucket its bytes are
/// counted with once there is a rate to count against.
#[derive(Default)]
struct Used {
    connections: u32,
    bucket: Option<Bucket>,
}

impl Used {
    /// Whether it has a connection now, or took from its bucket lately
    /// enough that the bucket isn't full again.
    fn is_in_use(&mut self, rate: Option<Rate>, now: Instant) -> bool {
        if self.connections > 0 {
            return true;
        }
        match (self.bucket.as_mut(), rate) {
            (Some(bucket), Some(rate)) => !bucket.is_full(rate, now),
            _ => false,
        }
    }
}

impl Usage {
    /// Count a new connection that proved `key`, unless the key has as
    /// many as it may.
    pub fn admit_key(&mut self, key: Key, limits: &KeyLimits) -> bool {
        let used = self.keys.entry(key).or_default();
        if at_limit(used.connections, limits.connections) {
            return false;
        }
        used.connections += 1;
        true
    }

    /// Whether `key` would have room for one more connection once `freed`
    /// of its connections were given back.
    pub fn has_room_freeing(&self, key: Key, freed: u32, limits: &KeyLimits) -> bool {
        let connections = self.keys.get(&key).map_or(0, |used| used.connections);
        !at_limit(connections.saturating_sub(freed), limits.connections)
    }

    /// `key` sends `bytes`: how long they are held back for.
    pub fn take(&mut self, key: Key, bytes: usize, limits: &KeyLimits, now: Instant) -> Duration {
        let Some(rate) = limits.rate() else { return Duration::ZERO };
        let sent = self.keys.entry(key).or_default().bucket.get_or_insert_with(|| Bucket::full(rate, now));
        sent.take(bytes as f64, rate, now)
    }

    /// Forget every key that uses nothing now and is owed its whole burst
    /// again: a key that comes back finds what it would have had anyway.
    pub fn forget_unused_keys(&mut self, key: &KeyLimits, now: Instant) {
        let rate = key.rate();
        self.keys.retain(|_, used| used.is_in_use(rate, now));
    }

    fn release_key(&mut self, key: Key) {
        if let Some(used) = self.keys.get_mut(&key) {
            used.connections = used.connections.saturating_sub(1);
        }
    }
}

fn at_limit(count: u32, limit: Option<NonZeroU32>) -> bool {
    limit.is_some_and(|limit| count >= limit.get())
}

/// One connection's slot in its key's count, given back when it is
/// dropped.
pub(crate) struct KeySlot {
    usage: Arc<Mutex<Usage>>,
    key: Key,
}

impl KeySlot {
    /// A slot for a new connection that proved `key`, if it may have one.
    pub fn take(usage: &Arc<Mutex<Usage>>, key: Key, limits: &KeyLimits) -> Option<KeySlot> {
        let admitted = usage.lock().unwrap().admit_key(key, limits);
        admitted.then(|| KeySlot { usage: usage.clone(), key })
    }
}

impl Drop for KeySlot {
    fn drop(&mut self) {
        self.usage.lock().unwrap().release_key(self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::by_hand::signer::TestSigner;
    use crate::server::limits::Limits;
    use yori_relay_protocol::key::Signer as _;

    fn limits(text: &str) -> Limits {
        Limits::parse(text).unwrap()
    }

    #[test]
    fn a_key_has_only_as_many_connections_as_it_may() {
        let usage = Arc::new(Mutex::new(Usage::default()));
        let limits = limits("[key]\nconnections = 1\n").key;
        let key = TestSigner::generate().key();
        let first = KeySlot::take(&usage, key, &limits).unwrap();
        assert!(KeySlot::take(&usage, key, &limits).is_none());
        assert!(KeySlot::take(&usage, TestSigner::generate().key(), &limits).is_some());
        drop(first);
        assert!(KeySlot::take(&usage, key, &limits).is_some());
    }

    #[test]
    fn a_keys_bytes_past_its_rate_are_held_back_and_no_limit_holds_nothing() {
        let mut usage = Usage::default();
        let limited = limits("[key]\nbytes_per_second = 2000\nburst_bytes = 4000\n").key;
        let (key, start) = (TestSigner::generate().key(), Instant::now());
        assert_eq!(usage.take(key, 4000, &limited, start), Duration::ZERO);
        assert_eq!(usage.take(key, 1000, &limited, start), Duration::from_millis(500));
        // Another key has a burst of its own.
        let other = TestSigner::generate().key();
        assert_eq!(usage.take(other, 4000, &limited, start), Duration::ZERO);
        // The limit lifted: nothing more is waited for.
        assert_eq!(usage.take(key, 1 << 30, &KeyLimits::default(), start), Duration::ZERO);
    }

    #[test]
    fn a_key_that_left_keeps_its_debt_until_its_burst_is_back() {
        let usage = Arc::new(Mutex::new(Usage::default()));
        let limits = limits("[key]\nbytes_per_second = 2000\nburst_bytes = 4000\n");
        let (key, start) = (TestSigner::generate().key(), Instant::now());
        let slot = KeySlot::take(&usage, key, &limits.key).unwrap();
        usage.lock().unwrap().take(key, 5000, &limits.key, start);
        drop(slot);
        let mut usage = usage.lock().unwrap();
        usage.forget_unused_keys(&limits.key, start + Duration::from_secs(1));
        assert_eq!(usage.keys.len(), 1, "coming straight back gives no new burst");
        assert_eq!(usage.take(key, 4000, &limits.key, start + Duration::from_secs(1)), Duration::from_millis(1500));
        usage.forget_unused_keys(&limits.key, start + Duration::from_secs(60));
        assert!(usage.keys.is_empty());
    }
}
