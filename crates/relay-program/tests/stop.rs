//! How `yori-relay` stops: on SIGTERM or
//! SIGINT it closes every connection, over UDP and over TCP, so each
//! machine hears at once, far sooner than its silence would tell it, and
//! exits 0. A relay a test started stops once that test's process is gone.

use crate::support::{CertificateFiles, Running, relay};
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::{At, ByHand, Over};
use yori_relay::program::for_tests::STARTED_VAR;
use yori_relay_protocol::frame::SILENT_FOR;

/// How soon a machine hears its relay stop: a loopback round trip, far
/// under the silence it would otherwise be found gone by.
const HEARD_WITHIN: Duration = Duration::from_secs(1);

/// How long a stopping relay may take to exit: its wait, at most 2 s, and
/// a margin for a busy machine.
const EXITS_WITHIN: Duration = Duration::from_secs(4);

#[tokio::test]
async fn sigterm_closes_every_connection_and_it_exits_0() {
    stops_on(libc::SIGTERM, "SIGTERM").await;
}

#[tokio::test]
async fn sigint_closes_every_connection_and_it_exits_0() {
    stops_on(libc::SIGINT, "SIGINT").await;
}

/// A relay with a machine over UDP and one over TCP, sent `signal`.
async fn stops_on(signal: libc::c_int, named: &str) {
    assert!(HEARD_WITHIN < SILENT_FOR);
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    let mut command = relay(&[]);
    command.args(files.arguments());
    let mut running = Running::start(command);
    let at = running.listening().await;
    let mut over_udp = ByHand::proved(&at, &TestSigner::generate()).await;
    let mut over_tcp = ByHand::proved(&At { over: Over::Tcp, ..at }, &TestSigner::generate()).await;

    running.signal(signal);
    let heard = async { tokio::join!(over_udp.said(), over_tcp.said()) };
    assert_eq!(tokio::time::timeout(HEARD_WITHIN, heard).await.unwrap(), (None, None), "each machine hears");
    let status = running.exited_within(EXITS_WITHIN).expect("it ran on after it was stopped");
    assert!(status.success(), "{status}");
    let said = running.said();
    assert!(said.contains(&format!("yori-relay: stopping ({named}): closing its 2 connections")), "{said}");
    assert!(said.ends_with("yori-relay: stopped: every connection was told"), "{said}");
}

#[test]
fn a_relay_a_test_started_stops_once_that_process_is_gone() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    // A shell starts the relay with its own pid as the marker, says the
    // relay's pid, waits for a line, and exits: the relay's starter is gone.
    let mut shell = Command::new("/bin/sh");
    shell
        .env_clear()
        .arg("-c")
        .arg(format!("export {STARTED_VAR}=$$; \"$0\" \"$@\" </dev/null & echo $!; read line"))
        .arg(env!("CARGO_BIN_EXE_yori-relay"))
        .args(["--listen", "127.0.0.1:0"])
        .args(files.arguments())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut shell = shell.spawn().unwrap();
    let mut pid = String::new();
    BufReader::new(shell.stdout.take().unwrap()).read_line(&mut pid).unwrap();
    let orphan = Orphan(pid.trim().parse().unwrap());
    let (lines, said) = std::sync::mpsc::channel();
    let stderr = BufReader::new(shell.stderr.take().unwrap());
    // The relay holds the pipe until it exits: its end is the end of what
    // the relay says.
    std::thread::spawn(move || stderr.lines().map_while(Result::ok).try_for_each(|line| lines.send(line)));
    // The settings line comes first: the listening line is waited for.
    let listening = std::iter::from_fn(|| said.recv_timeout(EXITS_WITHIN).ok())
        .find(|line| line.starts_with("yori-relay: listening on "));
    assert!(listening.is_some(), "the relay never listened");

    writeln!(shell.stdin.take().unwrap()).unwrap();
    assert!(shell.wait().unwrap().success());
    let gone = Instant::now();
    let mut lines = Vec::new();
    while let Ok(line) = said.recv_timeout(EXITS_WITHIN) {
        lines.push(line);
    }
    assert!(lines.len() == 2 && gone.elapsed() < EXITS_WITHIN, "it ran on after its starter was gone: {lines:#?}");
    assert_eq!(
        lines,
        [
            "yori-relay: stopping (the process that started it is gone): closing its 0 connections",
            "yori-relay: stopped: every connection was told",
        ]
    );
    drop(orphan);
}

/// A relay this test didn't start itself, by its pid: killed when the test
/// ends, so one that doesn't stop as it should isn't left behind.
struct Orphan(libc::pid_t);

impl Drop for Orphan {
    fn drop(&mut self) {
        // SAFETY: a signal to a pid this test's shell started; once the
        // relay is gone the call fails, which is what is hoped for.
        unsafe { libc::kill(self.0, libc::SIGKILL) };
    }
}
