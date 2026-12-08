//! The relay's own certificate: a web certificate is
//! checked for the relay's name against trusted roots, a relay without a
//! public name is known by the pin of its key, and one that fails its
//! check is never spoken to, over UDP or TCP.

use std::path::Path;
use yori_relay::by_hand::certificates::{Certificates, NAME};
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::{WAIT, eventually};
use yori_relay::by_hand::{At, ByHand, NotProved};
use yori_relay::server::Identity;
use yori_relay_protocol::Pin;
use yori_relay_protocol::handshake::check::Check;

/// Whether a machine checking the relay as `at` says proves a key there:
/// if not, why. It leaves at once.
async fn connects(at: &At) -> Result<(), String> {
    match ByHand::try_proved(at, &TestSigner::generate()).await {
        Ok(connection) => {
            connection.leave().await;
            Ok(())
        }
        Err(NotProved::Unopened(unopened)) => Err(unopened.words()),
        Err(NotProved::Refused(why)) => Err(format!("refused: {why:?}")),
    }
}

#[tokio::test]
async fn a_web_certificate_is_checked_for_the_relays_name_against_trusted_roots() {
    let relay = TestRelay::start().await;
    let trusted = Check::Roots(relay.certificates.roots());
    let named = At { host: NAME.to_string(), check: trusted.clone(), ..relay.at_over_udp() };
    assert_eq!(connects(&named).await, Ok(()));
    let without_udp = relay.at_over_tcp();
    let over_tcp = At { host: NAME.to_string(), check: trusted.clone(), ..without_udp.clone() };
    assert_eq!(connects(&over_tcp).await, Ok(()));
    // Those two are gone again (`connects` keeps nothing).
    eventually(async || Some(relay.relay.counts().connections).filter(|there| *there == 0).ok_or(())).await.unwrap();

    // The right relay under another name; roots that never vouched for
    // it (another authority's, and this system's own).
    let other_name = At { host: "127.0.0.1".to_string(), check: trusted, ..relay.at_over_udp() };
    let other_roots = Check::Roots(Certificates::new().roots());
    for (what, check) in [("another authority", other_roots), ("the system's roots", Check::Web)] {
        for at in [&relay.at_over_udp(), &without_udp] {
            let refused = connects(&At { host: NAME.to_string(), check: check.clone(), ..at.clone() }).await;
            assert!(refused.is_err(), "{what}: {refused:?}");
        }
    }
    let refused = connects(&other_name).await;
    assert!(refused.is_err(), "{refused:?}");
    // Not one of them got as far as proving a key.
    assert_eq!(relay.relay.counts().connections, 0);
}

#[tokio::test]
async fn a_relay_without_a_public_name_is_known_by_its_pin() {
    let relay = TestRelay::start().await;
    // By address, with a certificate no root vouches for.
    assert_eq!(connects(&relay.at_over_udp()).await, Ok(()));
    let without_udp = relay.at_over_tcp();
    assert_eq!(connects(&without_udp).await, Ok(()));

    // Another relay's pin, and a certificate for the same name made by
    // someone else.
    let other = Certificates::new().identity().pin();
    assert_ne!(other, relay.relay.pin());
    for at in [relay.at_over_udp(), without_udp] {
        let refused = connects(&At { check: Check::Pinned(other), ..at }).await;
        assert!(refused.is_err(), "{refused:?}");
    }
    assert_eq!(relay.relay.counts().connections, 0);
    // A pin reads back from how it prints.
    assert_eq!(Pin::parse(&relay.relay.pin().to_string()).unwrap(), relay.relay.pin());
}

#[tokio::test]
async fn a_relays_certificate_and_key_are_read_from_pem_files() {
    let scratch = Scratch::new();
    let made = Certificates::new();
    let (certificate, key) = (scratch.0.join("relay.pem"), scratch.0.join("relay.key"));
    // Its own certificate, then the authority's.
    std::fs::write(&certificate, format!("{}{}", made.certificate.pem(), made.authority.pem())).unwrap();
    std::fs::write(&key, made.key.serialize_pem()).unwrap();
    let identity = Identity::read(&certificate, &key).await.unwrap();
    assert_eq!(identity.pin(), made.identity().pin());

    // Files that hold something else, or a key that isn't the
    // certificate's, saying which and nothing of a key.
    let other_key = scratch.0.join("other.key");
    std::fs::write(&other_key, Certificates::new().key.serialize_pem()).unwrap();
    let secret = made.key.serialize_pem();
    let why = async |certificate: &Path, key: &Path| {
        format!("{:#}", Identity::read(certificate, key).await.err().expect("it was read"))
    };
    let no_certificate = why(&key, &key).await;
    assert!(no_certificate.contains("holds no certificate"), "{no_certificate}");
    let no_key = why(&certificate, &certificate).await;
    assert!(no_key.contains("holds no private key"), "{no_key}");
    let missing = why(&scratch.0.join("none.pem"), &key).await;
    assert!(missing.contains("none.pem"), "{missing}");
    let mismatched = why(&certificate, &other_key).await;
    assert!(mismatched.contains("don't go together"), "{mismatched}");
    for said in [&no_certificate, &no_key, &missing, &mismatched] {
        assert!(secret.lines().filter(|line| !line.starts_with("-----")).all(|line| !said.contains(line)), "{said}");
    }
}

/// What `reading` came to, within [`WAIT`]. A reader that
/// waits on the FIFO at `fifo` past it is let go (its writing end is
/// opened and closed) before the test fails, so it fails and never hangs.
async fn within<T>(fifo: &Path, reading: impl Future<Output = T>) -> T {
    match tokio::time::timeout(WAIT, reading).await {
        Ok(read) => read,
        Err(_) => {
            use std::os::unix::fs::OpenOptionsExt as _;
            let release = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(fifo);
            drop(release);
            panic!("the FIFO at {} was waited on", fifo.display());
        }
    }
}

#[tokio::test]
async fn a_fifo_given_for_a_file_is_refused_and_never_waited_on() {
    let scratch = Scratch::new();
    let made = Certificates::new();
    let (certificate, key, fifo) = (scratch.0.join("relay.pem"), scratch.0.join("relay.key"), scratch.0.join("fifo"));
    std::fs::write(&certificate, made.certificate.pem()).unwrap();
    std::fs::write(&key, made.key.serialize_pem()).unwrap();
    let status = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success());

    for (certificate, key) in [(&fifo, &key), (&certificate, &fifo)] {
        let read = within(&fifo, Identity::read(certificate, key)).await;
        let why = format!("{:#}", read.err().expect("a FIFO was read"));
        assert!(why.contains("isn't a regular file"), "{why}");
    }
    let settings = yori_relay::server::Settings {
        udp: "127.0.0.1:0".parse().unwrap(),
        tcp: "127.0.0.1:0".parse().unwrap(),
        identity: made.identity(),
        limits: Some(fifo.clone()),
        timers: Default::default(),
        log: std::sync::Arc::new(|_| {}),
    };
    let started = within(&fifo, yori_relay::server::Relay::start(settings)).await;
    let why = format!("{:#}", started.err().expect("a FIFO was read as limits"));
    assert!(why.contains("isn't a regular file"), "{why}");
}
