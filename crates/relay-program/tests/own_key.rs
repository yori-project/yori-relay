//! `yori-relay` given no certificate: it keeps a key of its own, `relay.key`,
//! where `yori relay` kept it, in `YORI_HOME` as given, else in
//! `$HOME/.yori`, made private if missing; so a relay that moves from
//! `yori relay` keeps its key, and every machine pinned to it reaches it.
//! Each test runs it with only the variables it names.

use crate::support::{CertificateFiles, Running, pin_in, relay};
use std::os::unix::fs::PermissionsExt as _;
use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::server::Identity;
use yori_relay_protocol::handshake::check::Check;

/// The permission bits of `path`.
fn mode(path: &std::path::Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn it_makes_its_key_once_keeps_it_across_restarts_and_is_known_by_its_pin() {
    let scratch = Scratch::new();
    let home = scratch.0.join("home");
    // `--pin` makes the key, and says its pin.
    let pin = pin_in(&[("YORI_HOME", &home)], &[]).unwrap();
    let kept = home.join("relay.key");
    assert_eq!(mode(&kept), 0o600);
    let key_was = std::fs::read(&kept).unwrap();
    assert_eq!(pin_in(&[("YORI_HOME", &home)], &[]).unwrap(), pin, "the same key from one start to the next");

    // Run, it says where its key is kept, shows a certificate for that
    // key, and machines that know it by that pin reach it.
    let running = Running::start(relay(&[("YORI_HOME", &home)]));
    let at = running.listening().await;
    assert!(matches!(at.check, Check::Pinned(shown) if shown == pin), "{:?}", at.check);
    ByHand::proved(&at, &TestSigner::generate()).await;
    let said = running.said();
    let kept_line =
        format!("yori-relay: given no certificate, it shows one it made for its own key, kept in {}", kept.display());
    assert!(said.contains(&kept_line), "{said}");
    assert_eq!(std::fs::read(&kept).unwrap(), key_was, "its key is never written again");
}

#[test]
fn a_key_in_its_home_is_found_by_yori_home_and_by_home_alone() {
    let scratch = Scratch::new();
    // `YORI_HOME` as given, whatever `HOME` is.
    let given = scratch.0.join("relay-home");
    std::fs::create_dir(&given).unwrap();
    let there = Identity::own(&given).unwrap().pin();
    let elsewhere = scratch.0.join("someone-else");
    assert_eq!(pin_in(&[("YORI_HOME", &given), ("HOME", &elsewhere)], &[]).unwrap(), there);
    assert!(!elsewhere.exists(), "it looked in HOME though YORI_HOME was given");

    // `HOME` alone: its `.yori`.
    let home = scratch.0.join("someone");
    std::fs::create_dir_all(home.join(".yori")).unwrap();
    let there = Identity::own(&home.join(".yori")).unwrap().pin();
    assert_eq!(pin_in(&[("HOME", &home)], &[]).unwrap(), there);
}

#[test]
fn a_missing_home_is_made_with_its_parents_private_to_its_owner() {
    let scratch = Scratch::new();
    let home = scratch.0.join("srv").join("relay");
    pin_in(&[("YORI_HOME", &home)], &[]).unwrap();
    assert_eq!(mode(&home), 0o700);
    assert!(home.join("relay.key").is_file());
}

#[tokio::test]
async fn with_neither_home_it_fails_without_a_certificate_and_runs_with_one() {
    let (code, said) = pin_in(&[], &[]).unwrap_err();
    assert_eq!((code, said.trim()), (Some(1), "yori-relay: HOME is not set"));

    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    let certificate_s = Identity::read(&files.certificate, &files.key).await.unwrap().pin();
    assert_eq!(pin_in(&[], &files.arguments()).unwrap(), certificate_s);
    let mut command = relay(&[]);
    command.args(files.arguments());
    let running = Running::start(command);
    let at = running.listening().await;
    assert!(matches!(at.check, Check::Pinned(shown) if shown == certificate_s), "{:?}", at.check);
}
