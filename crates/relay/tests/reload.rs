//! A relay's certificate renewed in place: the files it was given are read
//! again, the new certificate is shown to new connections over UDP and TCP from
//! then on, the connections that are there go on, and a new certificate that
//! can't be used is refused, said in the log, and the one in use kept.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use yori_relay::by_hand::certificates::{Certificates, NAME};
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::waiting::eventually;
use yori_relay::by_hand::{At, ByHand};
use yori_relay::server::{Identity, Relay, Settings, Timers};
use yori_relay_protocol::Pin;
use yori_relay_protocol::frame::FromRelay;
use yori_relay_protocol::handshake::check::Check;
use yori_relay_protocol::key::Signer as _;

/// Replace `path` with `text` in one step, as a renewal does.
fn replace(path: &Path, text: &str) {
    let fresh = path.with_extension("new");
    std::fs::write(&fresh, text).unwrap();
    std::fs::rename(&fresh, path).unwrap();
}

/// Write `made`'s certificate and key to `certificate` and `key`.
fn write(made: &Certificates, certificate: &Path, key: &Path) {
    replace(certificate, &made.certificate.pem());
    replace(key, &made.key.serialize_pem());
}

/// Where `relay` is for a machine that knows it by `pin`, over UDP.
fn at(relay: &Relay, pin: Pin) -> At {
    At { check: Check::Pinned(pin), ..At::over_udp(relay) }
}

/// Whether a machine that knows `relay` by `pin` proves a key there, over
/// UDP and over TCP.
async fn connects(relay: &Relay, pin: Pin) -> [bool; 2] {
    let key = TestSigner::generate();
    let over = [at(relay, pin), At { check: Check::Pinned(pin), ..At::over_tcp(relay) }];
    let mut proved = [false; 2];
    for (at, proved) in over.iter().zip(&mut proved) {
        *proved = ByHand::try_proved(at, &key).await.is_ok();
    }
    proved
}

#[tokio::test]
async fn a_renewed_certificate_is_shown_to_new_connections_and_those_there_go_on() {
    let scratch = Scratch::new();
    let (certificate, key) = (scratch.0.join("relay.pem"), scratch.0.join("relay.key"));
    let first = Certificates::new();
    write(&first, &certificate, &key);
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = lines.clone();
    let relay = Relay::start(Settings {
        udp: "127.0.0.1:0".parse().unwrap(),
        tcp: "127.0.0.1:0".parse().unwrap(),
        identity: Identity::read(&certificate, &key).await.unwrap(),
        limits: None,
        timers: Timers { reread_every: Duration::from_millis(50), ..Timers::default() },
        log: Arc::new(move |line| log.lock().unwrap().push(line)),
    })
    .await
    .unwrap();
    let logged = || lines.lock().unwrap().join("\n");
    let old = relay.pin();
    let there = TestSigner::generate();
    let mut listener = ByHand::proved(&at(&relay, old), &there).await;
    listener.listen().await.unwrap();

    // Renewed with a key of its own: new connections are shown the new
    // certificate, and one that expects the old is refused.
    let renewed = Certificates::new();
    write(&renewed, &certificate, &key);
    let new = renewed.identity().pin();
    eventually(async || Some(relay.pin()).filter(|now| *now == new).ok_or(())).await.unwrap();
    assert!(logged().contains(&format!(
        "the certificate files changed: new connections are shown that certificate; it has a new key, whose pin \
         is {new}"
    )));
    assert_eq!(connects(&relay, new).await, [true, true]);
    assert_eq!(connects(&relay, old).await, [false, false]);

    // Renewed again for the same key, as most renewals are: the pin isn't
    // said, since it is the same.
    let again = rcgen::CertificateParams::new(vec![NAME.to_string()]).unwrap();
    replace(&certificate, &again.self_signed(&renewed.key).unwrap().pem());
    let said_twice = async || {
        let log = logged();
        Some(log.matches("the certificate files changed").count()).filter(|n| *n == 2).map(|_| log).ok_or(())
    };
    let log = eventually(said_twice).await.unwrap();
    assert_eq!(log.matches("whose pin is").count(), 1, "{log}");
    assert_eq!(relay.pin(), new);

    // The connection that was there goes on: a dial reaches it.
    let mut dialer = ByHand::proved(&at(&relay, new), &TestSigner::generate()).await;
    dialer.dial(there.key());
    assert!(matches!(listener.said().await, Some(FromRelay::Arrived { .. })));

    // A key that isn't the new certificate's, then a certificate file
    // that holds none: each refused, said, and the renewed one kept.
    replace(&key, &Certificates::new().key.serialize_pem());
    let said = eventually(async || Some(logged()).filter(|log| log.contains("don't go together")).ok_or(()));
    said.await.unwrap();
    replace(&key, &renewed.key.serialize_pem());
    replace(&certificate, "not a certificate\n");
    let said = eventually(async || Some(logged()).filter(|log| log.contains("holds no certificate")).ok_or(()));
    said.await.unwrap();
    let log = logged();
    assert_eq!(log.matches("can't be used, so the certificate shown stays as it was").count(), 2, "{log}");
    assert_eq!(relay.pin(), new);
    assert_eq!(connects(&relay, new).await, [true, true]);
    // Nothing of a key in what it said.
    let secret = renewed.key.serialize_pem();
    assert!(secret.lines().filter(|line| !line.starts_with("-----")).all(|line| !log.contains(line)), "{log}");
}
