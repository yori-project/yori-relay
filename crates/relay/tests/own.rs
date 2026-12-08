//! A relay given no certificate: it
//! makes a key of its own once, keeps it privately and never writes over
//! it, and shows a certificate it signs for that key, so its pin stays
//! the same from one start to the next. A key that can't be read is left
//! as it is and said, never replaced, and nothing of it is ever said.

use std::os::unix::fs::PermissionsExt as _;
use std::sync::Arc;
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::{At, ByHand};
use yori_relay::server::{Identity, Relay, Settings, Timers};
use yori_relay_protocol::handshake::check::Check;

#[tokio::test]
async fn a_relay_makes_its_own_key_once_keeps_it_and_is_known_by_its_pin() {
    let home = Scratch::new();
    let made = Identity::own(&home.0).unwrap();
    let file = Identity::own_key_file(&home.0);
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("-----BEGIN PRIVATE KEY-----\n"), "PKCS#8 PEM");
    let names: Vec<_> = std::fs::read_dir(&home.0).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(names, ["relay.key"], "no temp file left");

    // Started again: the same key, so the same pin; nothing written.
    let again = Identity::own(&home.0).unwrap();
    assert_eq!(again.pin(), made.pin());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);

    // Machines that know it by that pin reach it, over UDP and TCP.
    let relay = Relay::start(Settings {
        udp: "127.0.0.1:0".parse().unwrap(),
        tcp: "127.0.0.1:0".parse().unwrap(),
        identity: again,
        limits: None,
        timers: Timers::default(),
        log: Arc::new(|_| {}),
    })
    .await
    .unwrap();
    assert_eq!(relay.pin(), made.pin());
    let key = TestSigner::generate();
    for at in [At::over_udp(&relay), At::over_tcp(&relay)] {
        ByHand::proved(&At { check: Check::Pinned(made.pin()), ..at }, &key).await;
    }
}

#[test]
fn a_key_that_cant_be_read_is_left_as_it_is_and_never_said() {
    let home = Scratch::new();
    let file = Identity::own_key_file(&home.0);
    let secret = "-----BEGIN PRIVATE KEY-----\nc2VjcmV0LWJ5dGVzLWhlcmU=\n-----END PRIVATE KEY-----\n";
    std::fs::write(&file, secret).unwrap();
    let why = format!("{:#}", Identity::own(&home.0).err().expect("a damaged key was used"));
    assert!(why.contains("isn't a private key"), "{why}");
    assert!(!why.contains("c2VjcmV0"), "{why}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), secret, "left for its owner");

    // A link to a key is never followed.
    let elsewhere = home.0.join("elsewhere.key");
    std::fs::remove_file(&file).unwrap();
    std::fs::write(&elsewhere, "").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
    let why = format!("{:#}", Identity::own(&home.0).err().expect("a link was followed"));
    assert!(why.contains("symbolic link"), "{why}");
    assert!(std::fs::symlink_metadata(&file).unwrap().file_type().is_symlink(), "left where it was");
}
