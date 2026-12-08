//! A relay's limits: how much one device key may use, how
//! much one range of addresses may, and how much the relay takes in all.
//! Every number is the relay's own setting, in its limits file, read
//! again when the file changes (once it has stopped changing,
//! [`super::reread`]). What the file leaves out of a key's limits has no
//! limit, and so has a relay with no file. A range's and the relay's own
//! are never without one: keys cost nothing to make,
//! so without them one address, or a few, could make keys, prove them and
//! take every slot, or hold slots with handshakes they never finish.
//! What one shared address can expect is in the relay's README ("Its
//! limits").
//!
//! ```toml
//! [relay]
//! connections = 1024
//! handshakes_per_second = 256  # a quarter of its connections
//! handshake_burst = 1024       # as many as its connections
//! unproved = 256                # a quarter of its connections
//! telling = 64                 # a sixteenth of its connections
//! ranges = 65536               # 64 for each of its connections
//! nearly_full_percent = 75
//! fair_shares = 16
//!
//! [key]
//! bytes_per_second = 262144
//! burst_bytes = 4194304
//! machines = 16
//! connections = 4
//!
//! [address]                    # an IPv4 address, or an IPv6 /64
//! unproved = 16
//! proved = 256
//! handshakes_per_second = 32
//! handshake_burst = 64
//!
//! [ipv6_56]
//! unproved = 32
//! proved = 256
//! handshakes_per_second = 64
//! handshake_burst = 128
//!
//! [ipv6_48]
//! unproved = 64
//! proved = 512
//! handshakes_per_second = 128
//! handshake_burst = 256
//! ```

pub mod range;
pub mod relay;

use super::bucket::Rate;
use super::range::Level;
use super::reread::{self, Watched};
use anyhow::{Context as _, Result, bail};
use range::{Allowed, RangeLimits};
use relay::RelayLimits;
use serde::Deserialize;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use tokio::sync::watch;
use yori_relay_protocol::frame::MAX_PACKET;

/// The most of a limits file read: one is a few hundred bytes.
const MAX_FILE: u64 = 64 << 10;

/// A relay's limits. The default limits nothing but the relay's own use
/// and a range's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub relay: RelayLimits,
    pub key: KeyLimits,
    /// An address's: an IPv4 address, or an IPv6 /64.
    pub address: RangeLimits,
    pub ipv6_56: RangeLimits,
    pub ipv6_48: RangeLimits,
}

impl Limits {
    /// The rate the relay's new connections are counted at: never below
    /// what one address may start, as its limits say.
    pub(crate) fn relay_handshakes(&self) -> Rate {
        self.relay.handshakes(self.range(Level::Address).handshakes)
    }

    /// One range's fair share of the relay's rate: its rate and its burst
    /// divided by `[relay] fair_shares`, and a burst of at least one.
    pub(crate) fn handshake_share(&self) -> Rate {
        let (all, shares) = (self.relay_handshakes(), f64::from(self.relay.fair_shares.get()));
        Rate { per_second: all.per_second / shares, burst: (all.burst / shares).max(1.0) }
    }

    /// How many connections may wait to prove a key at once, from
    /// everyone: never fewer than one address may have unproved.
    pub(crate) fn relay_unproved(&self) -> usize {
        self.relay.unproved(self.range(Level::Address).unproved)
    }

    /// A range's fair share of the unproved connections: a
    /// range holding it or more loses its protection ([`FairPool`]) to any
    /// newcomer from a range with fewer unproved.
    ///
    /// [`FairPool`]: super::fair_pool::FairPool
    pub(crate) fn unproved_share(&self) -> usize {
        self.relay.pool_share(self.relay_unproved())
    }

    /// What a range of `level` may use.
    pub(crate) fn range(&self, level: Level) -> Allowed {
        match level {
            Level::Address => self.address.allowed(level),
            Level::Ipv6Prefix56 => self.ipv6_56.allowed(level),
            Level::Ipv6Prefix48 => self.ipv6_48.allowed(level),
        }
    }
}

/// What one device key may use, over every connection that proved it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyLimits {
    /// The bytes of packets it may send through the relay each second:
    /// at least one packet's ([`MAX_PACKET`]). Past it, its packets are
    /// held back, never its connection cut.
    pub bytes_per_second: Option<NonZeroU64>,
    /// The bytes it may send at once after a quiet time: a second's
    /// worth, when left out.
    pub burst_bytes: Option<NonZeroU64>,
    /// The machines (keys) it may have dials to at once.
    pub machines: Option<NonZeroU32>,
    /// The connections it may have at once.
    pub connections: Option<NonZeroU32>,
}

impl Limits {
    /// The limits a limits file's text sets.
    pub fn parse(text: &str) -> Result<Limits> {
        let limits: Limits = toml::from_str(text)?;
        limits.relay.check()?;
        if limits.key.burst_bytes.is_some() && limits.key.bytes_per_second.is_none() {
            bail!("`burst_bytes` means nothing without `bytes_per_second`");
        }
        if limits.key.bytes_per_second.is_some_and(|rate| rate.get() < MAX_PACKET as u64) {
            bail!("`bytes_per_second` is at least {MAX_PACKET}: a packet a second, or nothing passes");
        }
        Ok(limits)
    }
}

impl KeyLimits {
    /// The rate a key's bytes are counted at, if they are limited.
    pub(crate) fn rate(&self) -> Option<Rate> {
        let per_second = self.bytes_per_second?.get() as f64;
        let burst = self.burst_bytes.map_or(per_second, |burst| burst.get() as f64);
        Some(Rate { per_second, burst })
    }
}

/// The limits file at `path`: its text, and the limits it sets.
pub(crate) async fn read(path: &Path) -> Result<(String, Limits)> {
    let text = read_text(path).await.with_context(|| format!("reading the limits file {}", path.display()))?;
    let limits = Limits::parse(&text).with_context(|| format!("the limits file {} can't be used", path.display()))?;
    Ok((text, limits))
}

async fn read_text(path: &Path) -> Result<String> {
    let bytes = reread::read_capped(path, MAX_FILE).await?;
    String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("it isn't text"))
}

/// The limits file, watched ([`reread::reread`]): what it sets goes in
/// force through `limits`.
pub(crate) struct LimitsFile {
    pub path: PathBuf,
    pub limits: watch::Sender<Limits>,
}

impl Watched for LimitsFile {
    type Held = String;
    const NAME: &str = "the limits file";
    const KEPT: &str = "the limits stay as they were";

    async fn look(&self) -> Result<String> {
        read_text(&self.path).await
    }

    fn take(&mut self, text: &String) -> Result<String> {
        self.limits.send_replace(Limits::parse(text)?);
        Ok("the limits file changed: its limits are in force".to_string())
    }
}

#[cfg(test)]
mod tests;
