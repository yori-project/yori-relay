use super::*;
use crate::major::Major;
use quinn::congestion::{Controller, ControllerFactory};
use quinn_proto::RttEstimator;
use std::any::Any;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

const EXPECTED_STARTING_WINDOW: u64 = 1 << 20;
const TEST_MTU: u64 = 1400;
const TEST_STEP: Duration = Duration::from_millis(30);

/// A relay's QUIC connection and a machine's, on loopback, both built by
/// [`transport`] (the machine's through [`crate::handshake::quic::connect`]).
async fn quic_pair() -> (quinn::Connection, quinn::Connection) {
    let key = rcgen::KeyPair::generate().unwrap();
    let certificate =
        rcgen::CertificateParams::new(vec!["relay.invalid".to_string()]).unwrap().self_signed(&key).unwrap();
    let pin = crate::pin::of(certificate.der()).unwrap();
    let private = rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.der().clone()], private)
        .unwrap();
    tls.alpn_protocols = crate::major::quic_names(&crate::major::SPOKEN);
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls).unwrap();
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    server.transport_config(Arc::new(transport(true).unwrap()));
    let relay = quinn::Endpoint::server(server, "127.0.0.1:0".parse().unwrap()).unwrap();
    let machine = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let names = crate::major::quic_names(&[Major::One]);
    let tls = crate::handshake::check::tls(&crate::handshake::check::Check::Pinned(pin), names).unwrap();
    let connecting = crate::handshake::quic::connect(&machine, relay.local_addr().unwrap(), "relay.invalid", tls);
    let (machine, relay) = tokio::join!(connecting, async { relay.accept().await.unwrap().await.unwrap() });
    (relay, machine.unwrap_or_else(|_| panic!("no QUIC connection to the relay")))
}

/// Captures a real [`RttEstimator`] from a loopback QUIC handshake (`RttEstimator::new`
/// is crate-private in `quinn-proto`).
struct CaptureRtt {
    inner: Box<dyn Controller>,
    captured: Arc<OnceLock<RttEstimator>>,
}

impl Controller for CaptureRtt {
    fn on_sent(&mut self, now: Instant, bytes: u64, last_packet_number: u64) {
        self.inner.on_sent(now, bytes, last_packet_number);
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, app_limited: bool, rtt: &RttEstimator) {
        let _ = self.captured.set(*rtt);
        self.inner.on_ack(now, sent, bytes, app_limited, rtt);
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

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(Self { inner: self.inner.clone_box(), captured: self.captured.clone() })
    }

    fn initial_window(&self) -> u64 {
        self.inner.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

struct CaptureRttFactory(Arc<OnceLock<RttEstimator>>);

impl ControllerFactory for CaptureRttFactory {
    fn build(self: Arc<Self>, now: Instant, current_mtu: u16) -> Box<dyn Controller> {
        let inner = Arc::new(quinn::congestion::CubicConfig::default()).build(now, current_mtu);
        Box::new(CaptureRtt { inner, captured: self.0.clone() })
    }
}

/// A real [`RttEstimator`] from a loopback handshake, reused across tests.
async fn sample_rtt() -> RttEstimator {
    let captured = Arc::new(OnceLock::new());
    let key = rcgen::KeyPair::generate().unwrap();
    let certificate =
        rcgen::CertificateParams::new(vec!["relay.invalid".to_string()]).unwrap().self_signed(&key).unwrap();
    let pin = crate::pin::of(certificate.der()).unwrap();
    let private = rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.der().clone()], private)
        .unwrap();
    tls.alpn_protocols = crate::major::quic_names(&crate::major::SPOKEN);
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls).unwrap();
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    let mut cfg = transport(true).unwrap();
    cfg.congestion_controller_factory(Arc::new(CaptureRttFactory(captured.clone())));
    server.transport_config(Arc::new(cfg));
    let relay = quinn::Endpoint::server(server, "127.0.0.1:0".parse().unwrap()).unwrap();
    let machine = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let names = crate::major::quic_names(&[Major::One]);
    let tls = crate::handshake::check::tls(&crate::handshake::check::Check::Pinned(pin), names).unwrap();
    let connecting = crate::handshake::quic::connect(&machine, relay.local_addr().unwrap(), "relay.invalid", tls);
    let (_machine, _relay) = tokio::join!(connecting, async { relay.accept().await.unwrap().await.unwrap() });
    *captured.get().expect("handshake ACKed at least one packet")
}

/// A fresh controller straight from [`transport`], inspected through a live
/// connection so the test proves what `transport` actually installs.
async fn fresh_controller() -> Box<dyn Controller> {
    let (relay, _machine) = quic_pair().await;
    let mut controller = relay.congestion_state();
    controller.on_mtu_update(TEST_MTU as u16);
    controller
}

#[tokio::test]
async fn both_ends_start_with_a_one_mib_congestion_window() {
    let (relay, machine) = quic_pair().await;
    for (end, conn) in [("relay", &relay), ("machine", &machine)] {
        let state = conn.congestion_state();
        assert_eq!(state.initial_window(), EXPECTED_STARTING_WINDOW, "{end} initial_window");
        assert!(
            conn.stats().path.cwnd >= EXPECTED_STARTING_WINDOW,
            "{end} cwnd was {}, expected at least {EXPECTED_STARTING_WINDOW}",
            conn.stats().path.cwnd
        );
    }
}

#[tokio::test]
async fn loss_and_persistent_congestion_reduce_the_window() {
    let mut controller = fresh_controller().await;
    let start = controller.window();
    let t0 = Instant::now();

    // A single congestion event cuts the window by CUBIC's beta (0.7).
    controller.on_congestion_event(t0 + TEST_STEP, t0, false, TEST_MTU);
    let after_loss = controller.window();
    assert!(after_loss < start, "single loss did not cut window: {after_loss} vs {start}");
    assert!(after_loss <= (start * 3) / 4, "single loss cut too little: {after_loss} vs {start}");

    // Persistent congestion drops the window all the way to 2 * MTU.
    controller.on_congestion_event(t0 + 4 * TEST_STEP, t0 + 2 * TEST_STEP, true, TEST_MTU);
    assert_eq!(controller.window(), 2 * TEST_MTU, "persistent congestion should drop to 2 * MTU");
}

#[tokio::test]
async fn app_limited_acks_recover_a_window_shrunk_by_isolated_losses() {
    let mut controller = fresh_controller().await;
    let rtt = sample_rtt().await;
    let mut now = Instant::now();

    // Repeated isolated losses shrink the window far below the starting window.
    for _ in 0..15 {
        let sent = now;
        now += TEST_STEP;
        controller.on_congestion_event(now, sent, false, TEST_MTU);
    }
    let shrunk = controller.window();
    assert!(shrunk < EXPECTED_STARTING_WINDOW / 10, "expected a deeply shrunk window, got {shrunk}");

    // Clean ACKs while application-limited must recover back to the starting window.
    for _ in 0..2000 {
        let sent = now;
        now += TEST_STEP;
        controller.on_ack(now, sent, TEST_MTU, true, &rtt);
        if controller.window() >= EXPECTED_STARTING_WINDOW {
            break;
        }
    }
    assert!(
        controller.window() >= EXPECTED_STARTING_WINDOW,
        "app-limited ACKs did not recover window: {} (shrunk to {shrunk})",
        controller.window()
    );

    // Once back at or above the starting window, app-limited ACKs stop growing it.
    let recovered = controller.window();
    for _ in 0..500 {
        let sent = now;
        now += TEST_STEP;
        controller.on_ack(now, sent, TEST_MTU, true, &rtt);
    }
    assert_eq!(controller.window(), recovered, "app-limited ACKs must not grow past the starting window");
}

#[tokio::test]
async fn app_limited_acks_recover_a_window_after_persistent_congestion() {
    let mut controller = fresh_controller().await;
    let rtt = sample_rtt().await;
    let mut now = Instant::now();

    controller.on_congestion_event(now + TEST_STEP, now, true, TEST_MTU);
    assert_eq!(controller.window(), 2 * TEST_MTU);
    now += TEST_STEP;

    // Clean ACKs while application-limited reopen the window via slow start then CA.
    for _ in 0..2000 {
        let sent = now;
        now += TEST_STEP;
        controller.on_ack(now, sent, TEST_MTU, true, &rtt);
        if controller.window() >= EXPECTED_STARTING_WINDOW {
            break;
        }
    }
    assert!(
        controller.window() >= EXPECTED_STARTING_WINDOW,
        "app-limited ACKs did not recover after persistent congestion: {}",
        controller.window()
    );
}

#[tokio::test]
async fn app_limited_acks_do_not_grow_above_the_starting_window() {
    let mut controller = fresh_controller().await;
    let rtt = sample_rtt().await;
    let mut now = Instant::now();
    let start = controller.window();

    for _ in 0..500 {
        let sent = now;
        now += TEST_STEP;
        controller.on_ack(now, sent, TEST_MTU, true, &rtt);
    }
    assert_eq!(controller.window(), start, "idle/app-limited connection must stay bounded at starting window");
}

#[tokio::test]
async fn full_window_acks_still_grow_past_the_starting_window() {
    let mut controller = fresh_controller().await;
    let rtt = sample_rtt().await;
    let mut now = Instant::now();
    let start = controller.window();

    for _ in 0..10 {
        let sent = now;
        now += TEST_STEP;
        controller.on_ack(now, sent, TEST_MTU, false, &rtt);
    }
    assert!(
        controller.window() > start,
        "non-app-limited ACKs should still grow above the starting window: {} vs {start}",
        controller.window()
    );
}
