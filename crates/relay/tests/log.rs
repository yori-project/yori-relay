//! What a relay logs: counts, and never a key or an
//! address, whatever the machines that reach it do.

use std::time::Duration;
use yori_relay::by_hand::ByHand;
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::eventually;
use yori_relay::server::Timers;
use yori_relay_protocol::key::Signer as _;

/// Every way the relay could write `key`: its bytes, in hex, and the
/// contract's own printing of it. (A daemon's ways of writing a key are
/// its own, and the relay knows nothing of them.)
fn written(key: &TestSigner) -> Vec<String> {
    let key = key.key();
    let hex: String = key.as_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    vec![hex, format!("{key:?}")]
}

#[tokio::test]
async fn the_log_holds_counts_and_never_a_key_or_an_address() {
    let timers =
        Timers { count_every: Duration::from_millis(50), reread_every: Duration::from_millis(50), ..Timers::default() };
    let relay = TestRelay::with(Some("[key]\nbytes_per_second = 4000\n"), timers).await;

    // What a relay sees in a day: machines that listen, dial and pass
    // packets, over UDP and TCP, and ones turned away.
    let (listener_key, dialer_key) = (TestSigner::generate(), TestSigner::generate());
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &dialer_key).await;
    dialer.dial(listener_key.key());
    let (arrived, _) = listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    assert!(dialer.send(dial, &[7; 300]));
    assert_eq!(listener.packet().await, (arrived, vec![7; 300]));
    let over_tcp = ByHand::proved(&relay.at_over_tcp(), &TestSigner::generate()).await;
    let mut second = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    assert!(second.listen().await.is_err());
    let nobody = TestSigner::generate();
    dialer.dial(nobody.key());
    assert!(dialer.dialed().await.is_err());
    std::fs::write(&relay.limits, "[key]\nbytes_per_second = 5000\n").unwrap();

    // Wait for a line that counts all of it.
    let counted = eventually(async || {
        let logged = relay.logged();
        let counted = logged.iter().any(|line| line.contains("1 packets") && line.contains("turned away"));
        let reread = logged.iter().any(|line| line.contains("limits file changed"));
        (counted && reread).then_some(()).ok_or(logged)
    });
    counted.await.unwrap();

    let logged = relay.logged().join("\n");
    for key in [&listener_key, &dialer_key, &nobody] {
        for written in written(key) {
            assert!(!logged.contains(&written), "a key ({written}) in the log:\n{logged}");
        }
    }
    for address in [dialer.address, listener.address, over_tcp.address] {
        let port = address.unwrap().port().to_string();
        assert!(!logged.contains(&port), "a port ({port}) in the log:\n{logged}");
    }
    for address in ["127.0.0.1", "::1", "localhost"] {
        assert!(!logged.contains(address), "an address ({address}) in the log:\n{logged}");
    }
}
