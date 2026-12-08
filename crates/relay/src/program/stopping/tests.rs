use super::*;
use crate::by_hand::ByHand;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::WAIT;
use std::sync::{Arc, Mutex};

/// A relay with one machine on it over UDP, which keeps its endpoint
/// draining for a moment after a close; the stops a test sends; and what
/// the relay logs.
async fn relay_with_a_machine()
-> (Relay, ByHand, mpsc::UnboundedSender<Stop>, mpsc::UnboundedReceiver<Stop>, Arc<Mutex<Vec<String>>>) {
    let TestRelay { relay, lines, .. } = TestRelay::start().await;
    let machine = ByHand::proved(&crate::by_hand::At::over_udp(&relay), &TestSigner::generate()).await;
    let (stops, heard) = mpsc::unbounded_channel();
    (relay, machine, stops, heard, lines)
}

#[tokio::test]
async fn a_second_stop_ends_the_wait_at_once() {
    let (relay, _machine, stops, mut heard, lines) = relay_with_a_machine().await;
    stops.send(Stop::Signal(Signal::Term)).unwrap();
    stops.send(Stop::Signal(Signal::Int)).unwrap();
    // A wait far longer than the test's: only the second stop ends it.
    let stopping = until_stopped(relay, &mut heard, WAIT * 10);
    tokio::time::timeout(WAIT, stopping).await.expect("the second stop didn't end the wait");
    let lines = lines.lock().unwrap().clone();
    assert!(lines.contains(&"stopping (SIGTERM): closing its 1 connection".to_string()), "{lines:#?}");
    assert_eq!(
        lines.last().unwrap(),
        "stopped at once (a second SIGINT): some connections may not have been told",
        "{lines:#?}"
    );
}

#[tokio::test]
async fn the_wait_ends_when_its_time_passes_with_a_connection_still_draining() {
    let (relay, _machine, stops, mut heard, lines) = relay_with_a_machine().await;
    stops.send(Stop::StarterGone).unwrap();
    // No time at all: the machine's connection has only begun to drain.
    tokio::time::timeout(WAIT, until_stopped(relay, &mut heard, Duration::ZERO)).await.unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(
        lines.contains(&"stopping (the process that started it is gone): closing its 1 connection".to_string()),
        "{lines:#?}"
    );
    assert_eq!(lines.last().unwrap(), "stopped: 0 s passed before every connection was told", "{lines:#?}");
}

#[tokio::test]
async fn a_stop_with_time_to_drain_tells_every_connection_and_its_machine_hears_at_once() {
    let (relay, mut machine, stops, mut heard, lines) = relay_with_a_machine().await;
    stops.send(Stop::Signal(Signal::Int)).unwrap();
    tokio::time::timeout(WAIT, until_stopped(relay, &mut heard, STOP_WAIT)).await.unwrap();
    assert_eq!(lines.lock().unwrap().last().unwrap(), "stopped: every connection was told");
    assert_eq!(tokio::time::timeout(Duration::from_secs(1), machine.said()).await.unwrap(), None);
}

#[test]
fn one_connection_is_said_as_one() {
    assert_eq!(its_connections(0), "its 0 connections");
    assert_eq!(its_connections(1), "its 1 connection");
    assert_eq!(its_connections(12), "its 12 connections");
}
