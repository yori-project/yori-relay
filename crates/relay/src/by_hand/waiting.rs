//! Waiting in a test for what the relay does, without sleeping a fixed
//! time: what it counts or logs, which nothing tells a test of.

use std::time::Duration;

/// How long anything is waited for before the test fails.
pub const WAIT: Duration = Duration::from_secs(10);

/// A relay's grace for a quiet holder's place, for a test that waits it
/// out: far above a loopback round trip, far below [`WAIT`].
pub const SHORT_GRACE: Duration = Duration::from_millis(300);

/// How often what is waited for is looked at.
const POLL: Duration = Duration::from_millis(10);

/// Poll `check` until it gives `Ok`, or [`WAIT`] is up: its value, or
/// what it saw last, for the failure to say.
pub async fn eventually<T, S>(mut check: impl AsyncFnMut() -> Result<T, S>) -> Result<T, S> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        match check().await {
            Ok(value) => return Ok(value),
            Err(seen) if tokio::time::Instant::now() >= deadline => return Err(seen),
            Err(_) => tokio::time::sleep(POLL).await,
        }
    }
}

/// Wait until `holds` does, failing the test as `what` if it doesn't
/// within [`WAIT`].
pub async fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let held = eventually(async || if holds() { Ok(()) } else { Err(()) }).await;
    assert!(held.is_ok(), "{what}: not within {} s", WAIT.as_secs());
}
