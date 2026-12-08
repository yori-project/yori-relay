//! Reading a relay's own files again while it runs: its limits file, and the
//! certificate and key it was given, which are renewed in place. Each is looked
//! at every few seconds, and what it says is put in force once it is no longer
//! what is in force and two looks running found the same: a file caught half
//! written (empty, or cut short) is never taken for its owner's word.
//! What can't be read or used changes nothing, and the log says so once
//! for each such text.

use super::Log;
use crate::server::files::{self, Read};
use anyhow::{Result, bail};
use std::path::Path;
use std::time::Duration;

/// Files a relay reads again, and what it does with what they hold.
pub(crate) trait Watched: Send + 'static {
    /// What the files hold.
    type Held: PartialEq + Clone + Send + Sync;
    /// How the log names them.
    const NAME: &str;
    /// What the log says stays when they can't be read or used.
    const KEPT: &str;

    /// What they hold now.
    fn look(&self) -> impl Future<Output = Result<Self::Held>> + Send;

    /// Put what they hold in force: what the log says of it, or why it
    /// can't be used.
    fn take(&mut self, held: &Self::Held) -> Result<String>;
}

/// Look at `watched` every `every`, from `in_force` (what it held when the
/// relay started), for as long as the relay runs.
pub(crate) async fn reread<W: Watched>(mut watched: W, mut in_force: W::Held, every: Duration, log: Log) {
    let mut readable = true;
    let mut seen = in_force.clone();
    let mut tick = tokio::time::interval(every);
    loop {
        tick.tick().await;
        let now = match watched.look().await {
            Ok(now) => now,
            Err(e) => {
                if std::mem::replace(&mut readable, false) {
                    log(format!("{} can't be read, so {}: {e:#}", W::NAME, W::KEPT));
                }
                continue;
            }
        };
        readable = true;
        let settled = now == seen;
        seen = now;
        if !settled || seen == in_force {
            continue;
        }
        match watched.take(&seen) {
            Ok(said) => log(said),
            Err(e) => log(format!("{} can't be used, so {}: {e:#}", W::NAME, W::KEPT)),
        }
        in_force.clone_from(&seen);
    }
}

/// The file at `path`, at most `max` bytes, read as every file of
/// Yori's is: a link is followed (renewal tools leave them), and what
/// isn't a regular file (a FIFO, a device) is refused, never waited on.
pub(crate) async fn read_capped(path: &Path, max: u64) -> Result<Vec<u8>> {
    let path = path.to_path_buf();
    let read = tokio::task::spawn_blocking(move || files::read_capped_following(&path, max)).await?;
    match read {
        Read::Bytes(bytes) => Ok(bytes),
        Read::Missing => bail!("there is no such file"),
        Read::Unreadable(why) => bail!("{why}"),
    }
}
