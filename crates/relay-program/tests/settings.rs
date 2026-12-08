//! The settings for tests, through the built program: a
//! relay a test started takes them and says so, one a person started says
//! it ignored each, and one given a setting it can't take exits 2 at once.
//! And the line saying where it listens, in both its shapes, which tests
//! read.

use crate::support::{CertificateFiles, Running, exited, relay, started_by_this_test};
use std::ffi::OsStr;
use std::net::{SocketAddr, TcpListener};
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::{At, ByHand, Over};
use yori_relay::program::for_tests::{COUNTS_VAR, STARTED_VAR, TCP_AT_VAR, TIMERS_VAR};

#[tokio::test]
async fn a_relay_a_test_started_takes_the_settings_for_tests_and_says_each() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    let counts = scratch.0.join("counts");
    let mut command = started_by_this_test(&[
        (TIMERS_VAR, OsStr::new("silent_for=500ms place_grace=300ms")),
        (COUNTS_VAR, counts.as_os_str()),
    ]);
    command.args(files.arguments());
    let running = Running::start(command);
    running.listening().await;
    let said = running.line_starting(&format!("yori-relay: {STARTED_VAR}")).await;
    assert_eq!(
        said,
        format!(
            "yori-relay: {STARTED_VAR} is set (by {}): this relay takes the settings for tests (for tests only): \
             {TIMERS_VAR} silent_for=500ms place_grace=300ms; {COUNTS_VAR} {}",
            std::process::id(),
            counts.display()
        )
    );
    assert!(counts.join("counts.sock").exists(), "it took the counts folder");
}

#[tokio::test]
async fn a_relay_a_person_started_ignores_each_setting_for_tests_and_says_so() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    let counts = scratch.0.join("counts");
    let mut command = relay(&[(COUNTS_VAR, &counts)]);
    command.env(TIMERS_VAR, "silent_for=nonsense").args(files.arguments());
    let running = Running::start(command);
    running.listening().await;
    for var in [TIMERS_VAR, COUNTS_VAR] {
        running.line_starting(&format!("yori-relay: {var} is for relays tests start only: ignored")).await;
    }
    assert!(!counts.exists(), "a person's relay made a counts folder");
    assert!(!running.said().contains("takes the settings for tests"), "{}", running.said());
}

#[test]
fn a_setting_for_tests_it_cannot_take_exits_2_naming_it() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    let cases: [(&str, String, &str); 4] = [
        (TIMERS_VAR, "silent_for=5s".to_string(), "isn't milliseconds"),
        (COUNTS_VAR, "relative/counts".to_string(), "isn't an absolute path"),
        (TCP_AT_VAR, "127.0.0.1:0".to_string(), "its port is 0"),
        // A pid that isn't its parent's: a test that didn't start it.
        (STARTED_VAR, "1".to_string(), "it isn't this relay's parent"),
    ];
    for (var, value, why) in cases {
        let mut command = started_by_this_test(&[(var, OsStr::new(&value))]);
        command.args(files.arguments()).args(["--listen", "127.0.0.1:0"]);
        let output = exited(&mut command);
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{var}={value}: {said}");
        assert!(
            said.starts_with(&format!("yori-relay: {var} {value:?} isn't a setting for tests it takes: ")),
            "{said}"
        );
        assert!(said.contains(why), "{said}");
        assert!(!said.contains("listening on"), "{said}");
    }
}

#[tokio::test]
async fn it_says_where_it_listens_in_one_shape_for_one_address_and_another_for_two() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);

    let mut together = relay(&[]);
    together.args(files.arguments());
    let running = Running::start(together);
    let at = running.listening().await;
    let pin = running.line_starting("yori-relay: listening on ").await.rsplit(' ').next().unwrap().to_string();
    assert_eq!(
        running.line_starting("yori-relay: listening on ").await,
        format!("yori-relay: listening on {} (UDP and TCP); its pin is {pin}", at.address)
    );

    let tcp = free_tcp_port();
    let mut apart = started_by_this_test(&[(TCP_AT_VAR, OsStr::new(&tcp.to_string()))]);
    apart.args(files.arguments());
    let running = Running::start(apart);
    let at = running.listening().await;
    assert_eq!(
        running.line_starting("yori-relay: listening on ").await,
        format!("yori-relay: listening on {} (UDP) and {tcp} (TCP); its pin is {pin}", at.address)
    );
    assert_ne!(at.address.port(), tcp.port(), "TCP listens at the setting's port, UDP at --listen's");
    // TCP is where it said.
    ByHand::proved(&At { address: tcp, over: Over::Tcp, ..at }, &TestSigner::generate()).await;
}

/// An address on loopback whose TCP port was free a moment ago.
fn free_tcp_port() -> SocketAddr {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap()
}
