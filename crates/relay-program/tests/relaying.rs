//! `yori-relay` given a certificate: it
//! runs with nothing else, no Yori home and no daemon, and passes packets
//! between two machines, which reach it over UDP and over TCP at the one
//! port it said. What it says names neither machine.

use crate::support::{CertificateFiles, Running, relay};
use yori_relay::by_hand::scratch::Scratch;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::{At, ByHand, Over};
use yori_relay_protocol::key::Signer as _;

/// Every way the relay could write `key`: its bytes, in hex, and the
/// contract's own printing of it (as `crates/relay/tests/log.rs` checks).
fn written(key: &TestSigner) -> Vec<String> {
    let key = key.key();
    let hex: String = key.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    vec![hex, format!("{key:?}")]
}

#[tokio::test]
async fn it_passes_a_packet_each_way_between_two_machines_with_no_home_and_no_daemon() {
    let scratch = Scratch::new();
    let files = CertificateFiles::made_in(&scratch.0);
    // A home it could make, to show it never does.
    let home = scratch.0.join("no-home-here");
    let mut command = relay(&[("YORI_HOME", &home)]);
    command.args(files.arguments());
    let running = Running::start(command);
    let at = running.listening().await;

    let (listener_key, dialer_key) = (TestSigner::generate(), TestSigner::generate());
    let mut listener = ByHand::proved(&at, &listener_key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&at, &dialer_key).await;
    dialer.dial(listener_key.key());
    let (arrived, address) = listener.arrived().await;
    assert_eq!(Some(address), dialer.address, "the listener is told where the relay saw the dialer");
    let dial = dialer.dialed().await.unwrap();
    assert!(dialer.send(dial, b"through the relay"));
    assert_eq!(listener.packet().await, (arrived, b"through the relay".to_vec()));
    assert!(listener.send(arrived, b"and back"));
    assert_eq!(dialer.packet().await, (dial, b"and back".to_vec()));

    // The one port it said takes TLS over TCP too. (A machine's end going
    // over to it is that end's, tested in `yori-relay-client`.)
    ByHand::proved(&At { over: Over::Tcp, ..at }, &TestSigner::generate()).await;

    let said = running.said();
    for key in [&listener_key, &dialer_key] {
        for written in written(key) {
            assert!(!said.contains(&written), "a key ({written}) in what it said:\n{said}");
        }
    }
    assert!(!home.exists(), "given a certificate, it made a Yori home");
}
