//! The counts socket of a relay a test started: its
//! answer, pinned against every count; each count read at the moment
//! once a machine heard what changed it, since the relay counts before it
//! tells; the counts read only after a wait, since nothing tells of them;
//! and its folder, private, its own, and gone once the relay stops.

use crate::support::{CertificateFiles, Running, counts_in, exited, started_by_this_test};
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::waiting::until;
use yori_relay::by_hand::{At, ByHand};
use yori_relay::server::Counts;
use yori_relay_protocol::frame::{DialRefused, FromRelay};
use yori_relay_protocol::key::Signer as _;

/// How many times each count read at the moment is tried: a site counted
/// after its tell fails some of them.
const TRIES: usize = 20;

/// A relay a test started, with a counts folder and these `timers` (and a
/// limits file holding `limits`, if any); where it is; and its counts
/// folder.
async fn counted_relay(scratch: &Scratch, timers: &str, limits: Option<&str>) -> (Running, At, PathBuf) {
    let files = CertificateFiles::made_in(&scratch.0);
    let counts = scratch.0.join("counts");
    let mut command = started_by_this_test(&[
        ("YORI_RELAY_TEST_COUNTS", counts.as_os_str()),
        ("YORI_RELAY_TEST_TIMERS", OsStr::new(timers)),
    ]);
    command.args(files.arguments());
    if let Some(limits) = limits {
        let file = scratch.0.join("limits.toml");
        std::fs::write(&file, limits).unwrap();
        command.arg("--limits").arg(file);
    }
    let running = Running::start(command);
    let at = running.listening().await;
    (running, at, counts)
}

/// Waited for: `holds` of the counts in `folder`.
async fn counts_until(folder: &Path, what: &str, holds: impl Fn(&Counts) -> bool) -> Counts {
    until(what, || holds(&counts_in(folder))).await;
    counts_in(folder)
}

#[tokio::test]
async fn its_answer_says_every_count_by_name() {
    let scratch = Scratch::new();
    // A burst of 1000 bytes, then 1.2 a millisecond: the dial (64) and
    // the first packet (100 and 64) pass in the burst, and the second
    // (900 and 64) is held back for some 160 ms.
    let limits = "[key]\nbytes_per_second = 1200\nburst_bytes = 1000\n";
    let (_running, at, folder) = counted_relay(&scratch, "count_every=60000ms", Some(limits)).await;
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&at, &listener_key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&at, &TestSigner::generate()).await;
    dialer.dial(listener_key.key());
    let (arrived, _) = listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    for size in [100, 900] {
        assert!(dialer.send(dial, &vec![1; size]));
        assert_eq!(listener.packet().await, (arrived, vec![1; size]));
    }
    // The listener's place, taken over by its machine from a new network.
    let mut taken = ByHand::taking_over(&at, &listener_key, &listener.secret.unwrap(), 1).await;
    taken.holds_its_secret().await;

    // Packets are counted just after they are handed on: waited for.
    let counts = counts_until(&folder, "both packets counted", |counts| counts.packets == 2).await;
    let Counts {
        connections,
        listening,
        dials,
        quiet,
        ranges,
        packets,
        bytes,
        held,
        dropped,
        refused,
        full,
        unproved,
        too_fast,
        relay_too_fast,
        over_share,
        unremembered,
        relay_unproved,
        unproved_ended,
        gone_unproved,
        quiet_ended,
        taken_over,
        left,
        listener_back,
        quiet_ended_for_key,
        unknown,
    } = counts;
    // The dialer, and the connection that took the listener's place over.
    assert_eq!((connections, listening, dials, quiet), (2, 1, 1, 0), "{counts:?}");
    // 127.0.0.1, one range, while its connections are there.
    assert_eq!(ranges, 1, "{counts:?}");
    assert_eq!((packets, bytes, held, dropped), (2, 1000, 1, 0), "{counts:?}");
    assert_eq!(taken_over, 1, "{counts:?}");
    let refusals = [refused, full, unproved, too_fast, relay_too_fast, over_share, unremembered, relay_unproved];
    assert_eq!(refusals, [0; 8], "{counts:?}");
    let ended = [unproved_ended, gone_unproved, quiet_ended, left, listener_back, quiet_ended_for_key, unknown];
    assert_eq!(ended, [0; 7], "{counts:?}");
}

#[tokio::test]
async fn a_place_left_is_counted_before_its_dials_hear() {
    let scratch = Scratch::new();
    let (_running, at, folder) = counted_relay(&scratch, "count_every=60000ms", None).await;
    for tried in 0..TRIES as u64 {
        // A place of its own for each try's dial: a place may make only so
        // many.
        let (leaver_key, mut dialer) = (TestSigner::generate(), ByHand::proved(&at, &TestSigner::generate()).await);
        let mut leaver = ByHand::proved(&at, &leaver_key).await;
        leaver.listen().await.unwrap();
        dialer.dial(leaver_key.key());
        leaver.arrived().await;
        let dial = dialer.dialed().await.unwrap();
        leaver.leave().await;
        assert_eq!(dialer.ended().await, dial);
        let counts = counts_in(&folder);
        // Each try's leaver, and each earlier try's dialer, left.
        assert_eq!(counts.left, 2 * tried + 1, "try {tried}: {counts:?}");
        assert_eq!((counts.connections, counts.listening, counts.dials), (1, 0, 0), "try {tried}: {counts:?}");
        dialer.leave().await;
    }
}

#[tokio::test]
async fn a_dial_given_up_is_counted_before_its_listener_hears() {
    let scratch = Scratch::new();
    let (_running, at, folder) = counted_relay(&scratch, "accepted_within=100ms", None).await;
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&at, &listener_key).await;
    listener.listen().await.unwrap();
    for tried in 0..TRIES {
        // A place of its own for each try's dial: a place may make only so
        // many.
        let mut dialer = ByHand::proved(&at, &TestSigner::generate()).await;
        dialer.dial(listener_key.key());
        // Heard of and never accepted: the relay gives it up and tells the
        // listener.
        let Some(FromRelay::Arrived { dial, .. }) = listener.said().await else { panic!("try {tried}: no dial") };
        assert_eq!(listener.said().await, Some(FromRelay::Ended { dial }), "try {tried}");
        let counts = counts_in(&folder);
        assert_eq!(counts.refused, tried as u64 + 1, "try {tried}: {counts:?}");
        assert_eq!(dialer.dialed().await, Err(DialRefused::NoAnswer));
        dialer.leave().await;
    }
}

#[tokio::test]
async fn a_connection_the_relay_ended_is_gone_from_the_counts_once_its_machine_sees_its_link_end() {
    let scratch = Scratch::new();
    let (_running, at, folder) = counted_relay(&scratch, "count_every=60000ms", None).await;
    for tried in 0..TRIES {
        let key = TestSigner::generate();
        let mut machine = ByHand::proved(&at, &key).await;
        machine.listen().await.unwrap();
        // A second proof is never sent on a proved connection: the relay
        // hangs up on it, and its place goes with it.
        machine.say(machine.proof(&key));
        assert_eq!(machine.said().await, None, "try {tried}");
        let counts = counts_in(&folder);
        assert_eq!((counts.connections, counts.listening), (0, 0), "try {tried}: {counts:?}");
    }
}

#[tokio::test]
async fn a_place_whose_holder_went_silent_is_quiet_once_its_machine_sees_its_link_end() {
    let scratch = Scratch::new();
    let timers = "silent_for=200ms place_grace=60000ms count_every=60000ms";
    let (_running, at, folder) = counted_relay(&scratch, timers, None).await;
    for tried in 0..TRIES {
        let mut machine = ByHand::proved(&at, &TestSigner::generate()).await;
        machine.listen().await.unwrap();
        // It says nothing: found silent, its link is dropped.
        assert_eq!(machine.said().await, None, "try {tried}");
        let counts = counts_in(&folder);
        assert_eq!(counts.quiet, tried as u64 + 1, "try {tried}: {counts:?}");
    }
}

#[tokio::test]
async fn a_refused_proof_and_a_range_forgotten_are_counted_only_after_a_wait() {
    let scratch = Scratch::new();
    let (_running, at, folder) = counted_relay(&scratch, "count_every=60000ms", None).await;
    let key = TestSigner::generate();
    let (mut refused, other) = (ByHand::unproved(&at).await, ByHand::unproved(&at).await);
    // A proof made for another connection: its signature isn't over this
    // one's handshake.
    refused.say(other.proof(&key));
    assert!(matches!(refused.said().await, Some(FromRelay::Refused(_))));
    drop(refused);
    // Counted as its slot is given back, once it closes. (The other, which
    // would count so too, is still there.)
    let counts = counts_until(&folder, "the refusal counted", |counts| counts.gone_unproved == 1).await;
    assert_eq!(counts.refused, 1, "{counts:?}");
    assert_eq!(counts.ranges, 1, "the other's range, while it is there: {counts:?}");
    // Its range is forgotten at a sweep, once nothing is there and nothing
    // is owed: no tell comes before.
    drop(other);
    counts_until(&folder, "the range forgotten", |counts| counts.ranges == 0).await;
}

#[test]
fn its_folder_is_private_from_its_making_refused_if_it_exists_and_gone_once_it_stops() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    let counts = scratch.0.join("counts");
    let mut command = started_by_this_test(&[("YORI_RELAY_TEST_COUNTS", counts.as_os_str())]);
    command.args(files.arguments());
    let mut running = Running::start(command);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(running.listening());
    let mode = std::fs::metadata(&counts).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "{mode:o}");

    running.signal(libc::SIGTERM);
    assert!(running.exited_within(Duration::from_secs(5)).is_some_and(|status| status.success()));
    assert!(!counts.exists(), "its counts folder outlived it");

    std::fs::create_dir(&counts).unwrap();
    std::fs::write(counts.join("someone's"), b"kept").unwrap();
    let mut again = started_by_this_test(&[("YORI_RELAY_TEST_COUNTS", counts.as_os_str())]);
    again.args(files.arguments()).args(["--listen", "127.0.0.1:0"]);
    let output = exited(&mut again);
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains(&format!("making the counts folder {}", counts.display())), "{said}");
    assert_eq!(std::fs::read(counts.join("someone's")).unwrap(), b"kept", "it touched what it didn't make");
}
