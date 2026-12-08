//! How a relay program stops: on its
//! first SIGTERM or SIGINT, or, for a relay a test started, once the
//! process that started it is gone, it closes every connection and waits
//! for each to drain, at most [`STOP_WAIT`], so a machine hears at once,
//! as it heard an in-process relay dropped. A second signal while it
//! waits ends it at once. Either way it exits 0: the stop was asked for,
//! and the log says whether every connection was told.
//!
//! The stops come as a stream ([`heard`]), so a test drives a second one
//! and the wait without real signals.

use crate::server::{Relay, Stopped};
use anyhow::Result;
use std::time::Duration;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;

/// The longest a stopping relay waits for its connections to drain: each
/// needs three of its probe timeouts, about a second for a machine 300 ms
/// away. Well inside what stops a relay that doesn't: Docker's 10 s,
/// systemd's 90 s.
pub const STOP_WAIT: Duration = Duration::from_secs(2);

/// How often a relay a test started looks at whether its starter is
/// still its parent: a process is re-parented when its parent dies, on
/// Linux and macOS.
const STARTER_LOOKED_AT_EVERY: Duration = Duration::from_millis(100);

/// What asks a relay to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Signal(Signal),
    /// The process that started it (a test) is no longer its parent.
    StarterGone,
}

/// A signal a relay stops on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Term,
    Int,
}

impl Signal {
    fn name(self) -> &'static str {
        match self {
            Signal::Term => "SIGTERM",
            Signal::Int => "SIGINT",
        }
    }
}

/// The stops this process hears from now on: SIGTERM and SIGINT, each
/// every time, and, given the pid of a `starter`, once its parent is no
/// longer that process.
pub fn heard(starter: Option<u32>) -> Result<mpsc::UnboundedReceiver<Stop>> {
    let (stops, heard) = mpsc::unbounded_channel();
    for (kind, said) in [(SignalKind::terminate(), Signal::Term), (SignalKind::interrupt(), Signal::Int)] {
        let mut signals = signal(kind)?;
        let stops = stops.clone();
        tokio::spawn(async move { while signals.recv().await.is_some() && stops.send(Stop::Signal(said)).is_ok() {} });
    }
    if let Some(starter) = starter {
        tokio::spawn(async move {
            let mut look = tokio::time::interval(STARTER_LOOKED_AT_EVERY);
            while std::os::unix::process::parent_id() == starter {
                look.tick().await;
            }
            let _ = stops.send(Stop::StarterGone);
        });
    }
    Ok(heard)
}

/// Run `relay` until `stops` asks it to stop, then stop it within
/// `within`, or at once on a second stop, saying so in its log.
pub async fn until_stopped(relay: Relay, stops: &mut mpsc::UnboundedReceiver<Stop>, within: Duration) {
    let log = relay.log();
    let first = next(stops).await;
    log(format!("stopping ({}): closing {}", why(first), its_connections(relay.counts().connections)));
    tokio::select! {
        stopped = relay.stop(within) => log(match stopped {
            Stopped::EveryConnectionTold => "stopped: every connection was told".to_string(),
            Stopped::OutOfTime => {
                format!("stopped: {} s passed before every connection was told", within.as_secs_f64())
            }
        }),
        second = next(stops) => log(format!(
            "stopped at once ({}): some connections may not have been told",
            match second {
                Stop::Signal(signal) => format!("a second {}", signal.name()),
                Stop::StarterGone => why(second),
            }
        )),
    }
}

/// `its 12 connections`, or `its 1 connection`.
fn its_connections(connections: u64) -> String {
    let noun = if connections == 1 { "connection" } else { "connections" };
    format!("its {connections} {noun}")
}

/// The next stop asked for; none, for ever, once nothing can ask.
async fn next(stops: &mut mpsc::UnboundedReceiver<Stop>) -> Stop {
    match stops.recv().await {
        Some(stop) => stop,
        None => std::future::pending().await,
    }
}

/// What asked for `stop`, as the log says it.
fn why(stop: Stop) -> String {
    match stop {
        Stop::Signal(signal) => signal.name().to_string(),
        Stop::StarterGone => "the process that started it is gone".to_string(),
    }
}

#[cfg(test)]
mod tests;
