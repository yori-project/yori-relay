//! What `yori-relay` is given: what it
//! can't use is said, `yori-relay: ` and why with its causes, and it exits
//! 1 having run nothing; an argument it can't take exits 2, as clap does.

use crate::support::{CertificateFiles, Running, exited, relay};
use std::path::Path;
use yori_relay::by_hand::scratch::Scratch;

/// How `yori-relay` given `files`, and the limits file `limits` if any,
/// ended, and what it said.
fn ended(files: &CertificateFiles, limits: Option<&Path>) -> (Option<i32>, String) {
    let mut command = relay(&[]);
    command.args(["--listen", "127.0.0.1:0"]).args(files.arguments());
    if let Some(limits) = limits {
        command.arg("--limits").arg(limits);
    }
    let output = exited(&mut command);
    (output.status.code(), String::from_utf8_lossy(&output.stderr).into_owned())
}

#[test]
fn it_says_what_is_wrong_with_what_it_was_given_and_runs_nothing() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    let not_a_certificate = CertificateFiles { certificate: files.key.clone(), key: files.key.clone() };
    let (code, said) = ended(&not_a_certificate, None);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.starts_with("yori-relay: ") && said.contains("holds no certificate"), "{said}");

    let limits = scratch.0.join("limits.toml");
    std::fs::write(&limits, "[key]\nconnections = 0\n").unwrap();
    let (code, said) = ended(&files, Some(&limits));
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.starts_with("yori-relay: ") && said.contains("limits.toml") && said.contains("can't be used"),
        "{said}"
    );

    let (code, said) = ended(&files, Some(&scratch.0.join("none.toml")));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.starts_with("yori-relay: ") && said.contains("none.toml"), "{said}");
}

#[test]
fn a_certificate_without_its_key_or_a_key_without_its_certificate_is_an_argument_error() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    for (half, file) in [("--certificate", &files.certificate), ("--key", &files.key)] {
        let output = exited(relay(&[]).arg(half).arg(file));
        assert_eq!(output.status.code(), Some(2), "{}", String::from_utf8_lossy(&output.stderr));
    }
}

#[tokio::test]
async fn it_takes_a_place_grace_only_within_what_machines_take() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    // At least twice the silence a holder is found gone by (#240): a grace
    // no longer than it would end a silent holder's place the moment it is
    // found quiet.
    for outside in ["59", "601"] {
        let output = exited(relay(&[]).args(files.arguments()).args(["--place-grace", outside]));
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{outside}: {said}");
        assert!(said.contains("--place-grace") && said.contains("60..=600"), "{outside}: {said}");
    }
    for within in ["60", "600"] {
        let mut command = relay(&[]);
        command.args(files.arguments()).args(["--place-grace", within]);
        Running::start(command).listening().await;
    }
}
