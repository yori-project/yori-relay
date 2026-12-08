//! A relay for a test: on loopback, with a certificate of its own under a
//! certificate authority made for it, its limits file in a scratch folder
//! of its own, and what it logs kept for the test to read.
//!
//! A test's relay and machines all run on the test's one thread (tokio's
//! test runtime), and the relay counts a packet in the step that passes
//! it: once a machine has a packet, the relay's counts include it.

use super::At;
use super::certificates::Certificates;
use super::scratch::Scratch;
use crate::server::{Relay, Settings, Timers};
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::net::TcpSocket;

/// How many times a relay is started on other ports when the ones picked
/// were taken meanwhile.
const PORT_TRIES: usize = 16;

/// A relay on loopback, what it logged, and how to reach it.
pub struct TestRelay {
    pub relay: Relay,
    pub lines: Arc<Mutex<Vec<String>>>,
    pub certificates: Certificates,
    /// Its limits file, when it was started with one.
    pub limits: PathBuf,
    _scratch: Scratch,
}

impl TestRelay {
    /// A relay with no limits.
    pub async fn start() -> TestRelay {
        TestRelay::with(None, Timers::default()).await
    }

    /// A relay whose limits file holds `limits`, if any, on one port
    /// for UDP and TCP.
    pub async fn with(limits: Option<&str>, timers: Timers) -> TestRelay {
        let ports = Ports { udp: anywhere(), tcp: anywhere() };
        TestRelay::on(ports, limits, timers).await.unwrap()
    }

    /// A relay for machines whose network lets no UDP through: at its
    /// TCP port's number, UDP is the socket that comes back, which never
    /// answers. (Its own UDP is on another port.)
    pub async fn where_udp_is_blocked() -> (TestRelay, UdpSocket) {
        // A UDP port whose TCP twin is free too: another is tried if not.
        for _ in 0..PORT_TRIES {
            let silent = UdpSocket::bind(anywhere()).unwrap();
            let ports = Ports { udp: anywhere(), tcp: silent.local_addr().unwrap() };
            if let Ok(relay) = TestRelay::on(ports, None, Timers::default()).await {
                return (relay, silent);
            }
        }
        panic!("no port was free for both a silent UDP socket and the relay's TCP");
    }

    /// A relay whose TCP is at `port` on 127.0.0.1, with its UDP on
    /// another: what takes UDP at `port` is the test's.
    pub async fn with_tcp_at(port: u16) -> anyhow::Result<TestRelay> {
        let ports = Ports { udp: anywhere(), tcp: SocketAddr::new(anywhere().ip(), port) };
        TestRelay::on(ports, None, Timers::default()).await
    }

    /// A relay whose limits file holds `limits`, whose UDP is at a port
    /// where TCP is refused: a machine that knows it by that port is
    /// answered over UDP alone. What holds that port for TCP comes back
    /// with it, bound and not listening, so nothing beside the test takes
    /// it. (The relay's own TCP is on another port.)
    pub async fn where_tcp_is_closed(limits: &str) -> (TestRelay, TcpSocket) {
        for _ in 0..PORT_TRIES {
            // Ports the OS picked for TCP: the one held, where the relay's
            // UDP goes, and one free a moment ago for the relay's TCP.
            // Others are tried if either was taken meanwhile.
            let refusing = TcpSocket::new_v4().unwrap();
            refusing.bind(anywhere()).unwrap();
            let tcp = std::net::TcpListener::bind(anywhere()).unwrap().local_addr().unwrap();
            let ports = Ports { udp: refusing.local_addr().unwrap(), tcp };
            if let Ok(relay) = TestRelay::on(ports, Some(limits), Timers::default()).await {
                return (relay, refusing);
            }
        }
        panic!("no ports were free for the relay beside the TCP one held");
    }

    async fn on(ports: Ports, limits: Option<&str>, timers: Timers) -> anyhow::Result<TestRelay> {
        let Ports { udp, tcp } = ports;
        let scratch = Scratch::new();
        let limits_file = scratch.0.join("limits.toml");
        if let Some(text) = limits {
            std::fs::write(&limits_file, text).unwrap();
        }
        let certificates = Certificates::new();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let log = lines.clone();
        let settings = Settings {
            udp,
            tcp,
            identity: certificates.identity(),
            limits: limits.map(|_| limits_file.clone()),
            timers,
            log: Arc::new(move |line| log.lock().unwrap().push(line)),
        };
        let relay = Relay::start(settings).await?;
        Ok(TestRelay { relay, lines, certificates, limits: limits_file, _scratch: scratch })
    }

    /// Where it is over UDP, known by its pin.
    pub fn at_over_udp(&self) -> At {
        At::over_udp(&self.relay)
    }

    /// Where it is over TCP, known by its pin.
    pub fn at_over_tcp(&self) -> At {
        At::over_tcp(&self.relay)
    }

    /// What it has logged so far.
    pub fn logged(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }
}

/// Where a relay listens for UDP and for TCP.
struct Ports {
    udp: SocketAddr,
    tcp: SocketAddr,
}

/// A port on 127.0.0.1 the OS picks.
fn anywhere() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}
