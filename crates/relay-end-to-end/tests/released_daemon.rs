//! A released daemon dials through this build's relay (S-137's second half
//! until then): the daemons people run must keep reaching a machine through a
//! new relay, before the hosted relay runs it. For release 0.1.0, the oldest
//! supported, and the latest, each fetched and checked: its `yori daemon`
//! in a home of its own, kept off every network service, runs `yori join … --at
//! y1:…` at a listener of this build's relay, which hears the dial arrive. The
//! listener reaches the relay over UDP and over TCP, in legacy and in major 1:
//! the released daemons speak legacy, so a dial crosses majors too.

use crate::home::Home;
use std::path::Path;
use std::time::Duration;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::WAIT;
use yori_relay::by_hand::{At, ByHand};
use yori_relay_end_to_end::releases::{self, Which};
use yori_relay_protocol::frame::FromRelay;
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::major::Major;

/// The oldest release this relay must keep working with: the first of the
/// joint releases. Daemons of the 0.4 releases before it were checked
/// once, when the repositories split, and none runs after that.
const OLDEST: &str = "0.1.0";

/// The daemon's `config.toml`: nothing of it reaches past the test.
const SETTINGS: &str = "check_for_updates = false\n\n[network]\nlisten = false\nlan = false\nrelay = \"off\"\n";

/// A key code `yori join` takes: words every release's list has. Nothing
/// checks it here: the listener only hears the dial arrive.
const CODE: &str = "otter-lamp-49-river";

#[tokio::test]
#[ignore = "fetches published Yori releases: run by `just released`"]
#[cfg_attr(
    not(any(
        all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
        all(target_os = "macos", target_arch = "aarch64")
    )),
    ignore = "no Yori release runs on this system: Linux on x86_64 or aarch64, and macOS on Apple silicon, have them"
)]
async fn a_released_daemon_dials_through_this_builds_relay() {
    let relay = TestRelay::start().await;
    for which in [Which::Version(OLDEST.to_string()), Which::Latest] {
        let released = releases::fetched(&releases::YORI, &which, releases::BUILD).await;
        let released = released.unwrap_or_else(|e| panic!("{which:?}: {e:#}"));
        for at in [relay.at_over_udp(), relay.at_over_tcp()] {
            for major in [Major::Legacy, Major::One] {
                dials_through(&at.clone().offering(&[major]), &released).await;
            }
        }
    }
}

/// `released`'s daemon, in a home of its own, dials a key listened for at
/// the relay `at`: the listener hears the dial arrive.
async fn dials_through(at: &At, released: &releases::Released) {
    let key = TestSigner::generate();
    let mut listener = ByHand::proved(at, &key).await;
    listener.listen().await.unwrap();
    let home = Home::new("daemon");
    let _daemon = daemon(released, &home.0).await;
    let _joining = yori(released, &home.0)
        .args(["join", CODE, "--at", &written(&key, at)])
        .stdout(std::fs::File::create(home.0.join("join.out")).unwrap())
        .stderr(std::fs::File::create(home.0.join("join.err")).unwrap())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let heard = tokio::time::timeout(WAIT, listener.said()).await;
    let said = || std::fs::read_to_string(home.0.join("join.err")).unwrap_or_default();
    match heard {
        Ok(Some(FromRelay::Arrived { .. })) => {}
        other => {
            let (version, major) = (&released.version, listener.major());
            panic!(
                "release {version}'s dial to a listener in {major:?} never arrived ({other:?}); `yori join` said: {}",
                said()
            )
        }
    }
}

/// `released`'s `yori daemon` in `home`, once its socket answers; stopped
/// when dropped.
async fn daemon(released: &releases::Released, home: &Path) -> tokio::process::Child {
    std::fs::write(home.join("config.toml"), SETTINGS).unwrap();
    let running = yori(released, home)
        .arg("daemon")
        .stdout(std::fs::File::create(home.join("daemon.out")).unwrap())
        .stderr(std::fs::File::create(home.join("daemon.err")).unwrap())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let socket = home.join("daemon.sock");
    let deadline = tokio::time::Instant::now() + WAIT;
    while tokio::net::UnixStream::connect(&socket).await.is_err() {
        assert!(tokio::time::Instant::now() < deadline, "release {}'s daemon never answered", released.version);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    running
}

/// `released`'s `yori`, with `home` its only home and nothing of the test's
/// environment.
fn yori(released: &releases::Released, home: &Path) -> tokio::process::Command {
    let mut yori = tokio::process::Command::new(&released.path);
    yori.env_clear()
        .env("YORI_HOME", home)
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .current_dir(home)
        .stdin(std::process::Stdio::null());
    yori
}

/// The `y1:` address of `key` at the relay `at`, as a daemon reads it: the
/// key's 32 bytes in lower-case base32 without padding, then where the
/// relay is and its pin.
fn written(key: &TestSigner, at: &At) -> String {
    let mut spec = data_encoding::Specification::new();
    spec.symbols.push_str("abcdefghijklmnopqrstuvwxyz234567");
    let base32 = spec.encoding().unwrap();
    let yori_relay_protocol::handshake::check::Check::Pinned(pin) = &at.check else { panic!("a relay by pin") };
    format!("y1:{}@{}#{pin}", base32.encode(key.key().as_bytes()), at.address)
}
