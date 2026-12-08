//! A token bucket: what a relay's rate limits are counted with. It fills at a
//! rate up to a burst; taking more than it holds leaves a debt, and the taker
//! waits until the debt is paid, which is how a key past its limit is slowed
//! without anything being cut.

use std::time::{Duration, Instant};

/// How fast a bucket fills, and how much it holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rate {
    pub per_second: f64,
    pub burst: f64,
}

/// What may be taken now. Below zero it is a debt.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bucket {
    tokens: f64,
    filled_at: Instant,
}

impl Bucket {
    /// A full bucket.
    pub fn full(rate: Rate, now: Instant) -> Bucket {
        Bucket { tokens: rate.burst, filled_at: now }
    }

    /// Take `amount` whether it is there or not; how long until what
    /// wasn't there has come.
    pub fn take(&mut self, amount: f64, rate: Rate, now: Instant) -> Duration {
        self.fill(rate, now);
        self.tokens -= amount;
        self.owed(rate, now)
    }

    /// Take `amount` only if it is there.
    pub fn take_if_there(&mut self, amount: f64, rate: Rate, now: Instant) -> bool {
        self.fill(rate, now);
        let there = self.tokens >= amount;
        if there {
            self.tokens -= amount;
        }
        there
    }

    /// Whether `amount` is there to take now.
    pub fn holds(&mut self, amount: f64, rate: Rate, now: Instant) -> bool {
        self.fill(rate, now);
        self.tokens >= amount
    }

    /// How long until the debt is paid at `rate`: nothing, without one.
    fn owed(&mut self, rate: Rate, now: Instant) -> Duration {
        self.fill(rate, now);
        match self.tokens < 0.0 {
            true => Duration::from_secs_f64(-self.tokens / rate.per_second),
            false => Duration::ZERO,
        }
    }

    /// Whether it holds all it can: nothing was taken for a while.
    pub fn is_full(&mut self, rate: Rate, now: Instant) -> bool {
        self.fill(rate, now);
        self.tokens >= rate.burst
    }

    /// When it will hold all it can at `rate`, if nothing more is taken.
    pub fn full_at(&self, rate: Rate) -> Instant {
        self.filled_at + Duration::from_secs_f64(((rate.burst - self.tokens) / rate.per_second).max(0.0))
    }

    fn fill(&mut self, rate: Rate, now: Instant) {
        let since = now.saturating_duration_since(self.filled_at).as_secs_f64();
        self.tokens = (self.tokens + since * rate.per_second).min(rate.burst);
        self.filled_at = now;
    }
}

/// Take one from `bucket`, full at `rate` when there is none yet, if it
/// has one now.
pub(crate) fn take_one(bucket: &mut Option<Bucket>, rate: Rate, now: Instant) -> bool {
    bucket.get_or_insert_with(|| Bucket::full(rate, now)).take_if_there(1.0, rate, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: Rate = Rate { per_second: 100.0, burst: 300.0 };

    #[test]
    fn a_burst_is_free_and_what_is_past_it_is_waited_for() {
        let start = Instant::now();
        let mut bucket = Bucket::full(RATE, start);
        assert_eq!(bucket.take(300.0, RATE, start), Duration::ZERO);
        assert_eq!(bucket.take(50.0, RATE, start), Duration::from_millis(500));
        // The debt adds up, and time pays it.
        assert_eq!(bucket.take(50.0, RATE, start), Duration::from_secs(1));
        assert_eq!(bucket.owed(RATE, start + Duration::from_millis(600)), Duration::from_millis(400));
        assert_eq!(bucket.owed(RATE, start + Duration::from_secs(1)), Duration::ZERO);
    }

    #[test]
    fn it_never_holds_more_than_its_burst() {
        let start = Instant::now();
        let mut bucket = Bucket::full(RATE, start);
        let later = start + Duration::from_secs(3600);
        assert!(bucket.is_full(RATE, later));
        assert_eq!(bucket.take(301.0, RATE, later), Duration::from_millis(10));
        assert!(!bucket.is_full(RATE, later));
        // Full again once the debt is paid and the whole burst is back.
        assert_eq!(bucket.full_at(RATE), later + Duration::from_millis(3010));
        assert!(!bucket.is_full(RATE, later + Duration::from_secs(3)));
        assert!(bucket.is_full(RATE, later + Duration::from_secs(4)));
    }

    #[test]
    fn taking_only_what_is_there_leaves_no_debt() {
        let start = Instant::now();
        let rate = Rate { per_second: 2.0, burst: 2.0 };
        let mut bucket = Bucket::full(rate, start);
        assert!(bucket.take_if_there(1.0, rate, start));
        assert!(bucket.take_if_there(1.0, rate, start));
        assert!(!bucket.take_if_there(1.0, rate, start));
        assert_eq!(bucket.owed(rate, start), Duration::ZERO);
        assert!(bucket.take_if_there(1.0, rate, start + Duration::from_millis(500)));
        assert!(!bucket.holds(1.0, rate, start + Duration::from_millis(500)));
        assert!(bucket.holds(1.0, rate, start + Duration::from_secs(1)));
    }
}
