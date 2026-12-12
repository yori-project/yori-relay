//! Congestion control for the outer QUIC connection between a machine and
//! a relay: CUBIC starting at [`STARTING_WINDOW`], letting clean
//! acknowledgements recover a reduced window back toward [`STARTING_WINDOW`]
//! even while the connection is application-limited.
//!
//! Each connection carried inside the relay's datagrams already runs its
//! own end-to-end congestion controller, including a port forward's
//! yielding delay-based controller. Quinn's default CUBIC starts at ~12 KiB
//! and never grows while application-limited: datagrams briefly queued
//! behind that small window or pacer look like path queuing to a yielding
//! connection inside, which backs off and leaves the outer connection
//! application-limited so its window never opens. On a long-lived
//! connection, isolated losses or a brief outage also shrink CUBIC's window
//! toward `2 * MTU` with no way to recover while low-rate traffic runs.
//!
//! Starting at 1 MiB and letting clean acknowledgements reopen a shrunk
//! window up to 1 MiB keeps the outer connection out of the way of carried
//! connections on clean and lightly-lossy paths, while preserving full
//! CUBIC backoff and pacing whenever real congestion occurs (including
//! reliable stream fallback on 1232-byte MTU paths or a peer that doesn't
//! yield) and preventing unbounded window growth while idle.

use quinn::congestion::{Controller, ControllerFactory, ControllerMetrics, Cubic, CubicConfig};
use quinn_proto::RttEstimator;
use std::any::Any;
use std::sync::Arc;
use std::time::Instant;

/// The congestion window a connection to a relay starts with, and the
/// ceiling to which clean acknowledgements may recover a reduced window
/// while the connection is application-limited.
///
/// 1 MiB gives >10× headroom over a 20 Mbit/s, 30 ms leg BDP (75 KiB) and
/// sustains >100 Mbit/s pacing even on a 100 ms leg, while letting standard
/// CUBIC grow further whenever a faster path fills it (`app_limited = false`).
pub(super) const STARTING_WINDOW: u64 = 1 << 20;

/// Constructs a [`RelayCubic`] controller for each QUIC connection to or
/// from a relay.
pub(super) struct RelayCubicFactory {
    cubic: Arc<CubicConfig>,
}

impl RelayCubicFactory {
    pub(super) fn new() -> Self {
        let mut cubic = CubicConfig::default();
        cubic.initial_window(STARTING_WINDOW);
        Self { cubic: Arc::new(cubic) }
    }
}

impl ControllerFactory for RelayCubicFactory {
    fn build(self: Arc<Self>, now: Instant, current_mtu: u16) -> Box<dyn Controller> {
        Box::new(RelayCubic { inner: Cubic::new(self.cubic.clone(), now, current_mtu) })
    }
}

#[derive(Clone)]
struct RelayCubic {
    inner: Cubic,
}

impl Controller for RelayCubic {
    fn on_sent(&mut self, now: Instant, bytes: u64, last_packet_number: u64) {
        self.inner.on_sent(now, bytes, last_packet_number);
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, app_limited: bool, rtt: &RttEstimator) {
        // Below `STARTING_WINDOW`, let clean ACKs reopen the window even
        // when the inner connections aren't filling it; at or above it,
        // honour `app_limited` so idle traffic never grows the window
        // without bound.
        let app_limited = app_limited && self.inner.window() >= STARTING_WINDOW;
        self.inner.on_ack(now, sent, bytes, app_limited, rtt);
    }

    fn on_end_acks(&mut self, now: Instant, in_flight: u64, app_limited: bool, largest_packet_num_acked: Option<u64>) {
        let app_limited = app_limited && self.inner.window() >= STARTING_WINDOW;
        self.inner.on_end_acks(now, in_flight, app_limited, largest_packet_num_acked);
    }

    fn on_congestion_event(&mut self, now: Instant, sent: Instant, is_persistent_congestion: bool, lost_bytes: u64) {
        self.inner.on_congestion_event(now, sent, is_persistent_congestion, lost_bytes);
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.inner.on_mtu_update(new_mtu);
    }

    fn window(&self) -> u64 {
        self.inner.window()
    }

    fn metrics(&self) -> ControllerMetrics {
        self.inner.metrics()
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        self.inner.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
