//! This build's machine end with a released relay: a relay already deployed
//! keeps serving machines of a new release until it is updated, so a new
//! machine must reach it. For `yori-relay` 0.1.0, fetched and checked, run
//! in a home of its own on loopback: this build's end, offering every major
//! it speaks, settles legacy with it over UDP and over TCP, proves its key,
//! dials, passes packets and takes a place over; offering only major 1, it
//! is told over TCP that the relay speaks only legacy.

use crate::home::Home;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::waiting::WAIT;
use yori_relay::by_hand::{At, ByHand, Over, Unopened};
use yori_relay_end_to_end::releases::{self, Which};
use yori_relay_protocol::Pin;
use yori_relay_protocol::handshake::check::Check;
use yori_relay_protocol::handshake::tcp::Opening;
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::major::{Major, SPOKEN};
use yori_relay_protocol::upgrade::answer::NotSwitched;

/// The relay release deployed when majors came: it speaks legacy alone.
const LEGACY_RELAY: &str = "0.1.0";

#[tokio::test]
#[ignore = "fetches a published relay release: run by `just released`"]
#[cfg_attr(
    not(any(
        all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
        all(target_os = "macos", target_arch = "aarch64")
    )),
    ignore = "no relay release runs on this system: Linux on x86_64 or aarch64, and macOS on Apple silicon, have them"
)]
async fn this_builds_end_reaches_a_released_relay_in_legacy_over_udp_and_tcp() {
    let which = Which::Version(LEGACY_RELAY.to_string());
    let released = releases::fetched(&releases::RELAY, &which, releases::RELAY_BUILD).await;
    let released = released.unwrap_or_else(|e| panic!("{which:?}: {e:#}"));
    let relay = RunningRelay::start(&released).await;
    for at in [relay.at.clone(), At { over: Over::Tcp, ..relay.at.clone() }] {
        dial_and_take_over(&at).await;
    }
    told_to_update_the_relay(&relay.at).await;
}

/// A listener and a dialer at `at`, each settling legacy: a packet each way,
/// then the listener's place taken over, its dial with it.
async fn dial_and_take_over(at: &At) {
    let key = TestSigner::generate();
    let mut listener = ByHand::proved(at, &key).await;
    assert_eq!(listener.major(), Major::Legacy);
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(at, &TestSigner::generate()).await;
    dialer.dial(key.key());
    let (arrived, _) = listener.arrived().await;
    let dialed = dialer.dialed().await.unwrap();
    assert!(dialer.send(dialed, b"there"));
    assert_eq!(listener.packet().await, (arrived, b"there".to_vec()));
    assert!(listener.send(arrived, b"back"));
    assert_eq!(dialer.packet().await, (dialed, b"back".to_vec()));

    let mut new = ByHand::taking_over(at, &key, &listener.secret.unwrap(), 1).await;
    assert_eq!(new.place.len(), 1, "its dial: {:?}", new.place);
    assert!(dialer.send(dialed, b"to the new network"));
    assert_eq!(new.packet().await, (arrived, b"to the new network".to_vec()));
}

/// Offering only major 1, as a machine will once legacy is dropped: over
/// TCP the relay's `426` lists legacy alone, the relay being the side to
/// update; over QUIC the handshake settles no name.
async fn told_to_update_the_relay(at: &At) {
    let tcp = At { over: Over::Tcp, ..at.clone() }.offering(&[Major::One]);
    let Err(Unopened::Opening(Opening::Switch(NotSwitched::NoMajorInCommon(majors)))) = ByHand::open(&tcp).await else {
        panic!("a relay of {LEGACY_RELAY} took a request for major 1 alone")
    };
    assert_eq!((majors.lowest, majors.highest), (0, 0));
    let quic = at.clone().offering(&[Major::One]);
    match ByHand::open(&quic).await {
        Err(Unopened::Connecting(_)) => {}
        Err(other) => panic!("over QUIC: {}", other.words()),
        Ok(_) => panic!("over QUIC it settled a name"),
    }
}

/// A released `yori-relay`, run on loopback in a home of its own with
/// nothing of the test's environment, and where it is; stopped when
/// dropped.
struct RunningRelay {
    at: At,
    _running: tokio::process::Child,
    _home: Home,
}

impl RunningRelay {
    async fn start(released: &releases::Released) -> RunningRelay {
        let home = Home::new("relay");
        let said = home.0.join("relay.err");
        let running = tokio::process::Command::new(&released.path)
            .env_clear()
            .env("YORI_HOME", home.0.join("home"))
            .env("PATH", "/usr/bin:/bin")
            .args(["--listen", "127.0.0.1:0"])
            .current_dir(&home.0)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&said).unwrap())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let at = listening(&said, &released.version).await;
        RunningRelay { at, _running: running, _home: home }
    }
}

/// Where the relay writing to `said` listens, over UDP and known by its
/// pin, from the line it says once it does: `yori-relay: listening on
/// <address> (UDP and TCP); its pin is sha256:…`.
async fn listening(said: &Path, version: &str) -> At {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let text = std::fs::read_to_string(said).unwrap_or_default();
        if let Some(line) = text.lines().find_map(|line| line.strip_prefix("yori-relay: listening on ")) {
            let words: Vec<&str> = line.split_whitespace().collect();
            let address: SocketAddr = words[0].parse().unwrap();
            let pin = Pin::parse(words.last().unwrap()).unwrap();
            let at = At {
                address,
                host: address.ip().to_string(),
                check: Check::Pinned(pin),
                over: Over::Udp,
                offers: vec![],
            };
            return at.offering(&SPOKEN);
        }
        assert!(tokio::time::Instant::now() < deadline, "relay {version} never said where it listens: {text}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
