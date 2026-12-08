//! A certificate renewed while the relay runs: a proof
//! made between a connection's handshake and the renewal names the relay
//! as the handshake showed it, and is taken over UDP and over TCP,
//! whatever the relay shows new connections by then; a QUIC handshake
//! the relay sent a retry finishes though a renewal came between the
//! retry and its answer; and the key the relay no longer shows isn't kept
//! in memory for it.

use crate::by_hand::scratch::Scratch;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::waiting::WAIT;
use crate::by_hand::{At, ByHand};
use crate::server::{Identity, Relay, Settings, Timers};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use yori_relay_protocol::frame::FromRelay;

/// A relay whose certificate and key are files in `scratch`, read again
/// every 50 ms, and those files.
async fn renewable(scratch: &Scratch) -> (Relay, PathBuf, PathBuf) {
    renewable_with(scratch, &made()).await
}

/// [`renewable`], showing `first` to begin with.
async fn renewable_with(scratch: &Scratch, first: &rcgen::CertifiedKey<rcgen::KeyPair>) -> (Relay, PathBuf, PathBuf) {
    let (certificate, key) = (scratch.0.join("relay.pem"), scratch.0.join("relay.key"));
    write(first, &certificate, &key);
    let relay = Relay::start(Settings {
        udp: "127.0.0.1:0".parse().unwrap(),
        tcp: "127.0.0.1:0".parse().unwrap(),
        identity: Identity::read(&certificate, &key).await.unwrap(),
        limits: None,
        timers: Timers { reread_every: Duration::from_millis(50), ..Timers::default() },
        log: Arc::new(|_| {}),
    })
    .await
    .unwrap();
    (relay, certificate, key)
}

fn made() -> rcgen::CertifiedKey<rcgen::KeyPair> {
    rcgen::generate_simple_self_signed(vec!["relay.invalid".to_string()]).unwrap()
}

/// `made`'s certificate and key, each written over its file in one step.
fn write(made: &rcgen::CertifiedKey<rcgen::KeyPair>, certificate: &Path, key: &Path) {
    for (path, text) in [(certificate, made.cert.pem()), (key, made.signing_key.serialize_pem())] {
        let fresh = path.with_extension("new");
        std::fs::write(&fresh, text).unwrap();
        std::fs::rename(&fresh, path).unwrap();
    }
}

/// Renew `relay`'s certificate with a key of its own, and wait until it
/// shows it.
async fn renew(relay: &Relay, certificate: &Path, key: &Path) {
    let old = relay.pin();
    write(&made(), certificate, key);
    let deadline = tokio::time::Instant::now() + WAIT;
    while relay.pin() == old {
        assert!(tokio::time::Instant::now() < deadline, "the renewal was never read");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_proof_names_what_its_handshake_was_shown_though_a_renewal_came_between() {
    let scratch = Scratch::new();
    let (relay, certificate, key) = renewable(&scratch).await;
    for at in [At::over_udp, At::over_tcp] {
        // Its handshake is done, with what the relay shows now; then the
        // relay is renewed with a key of its own before the proof comes.
        let mut machine = ByHand::unproved(&at(&relay)).await;
        renew(&relay, &certificate, &key).await;
        machine.say(machine.proof(&TestSigner::generate()));
        let answer = machine.said().await;
        assert!(matches!(answer, Some(FromRelay::Proved { .. })), "{answer:?}");
    }
}

#[tokio::test]
async fn a_renewal_between_a_quic_retry_and_its_answer_breaks_no_handshake() {
    let scratch = Scratch::new();
    let first = made();
    let (relay, certificate, key) = renewable_with(&scratch, &first).await;
    let (front, mut path) = HoldingAfterARetry::start(relay.udp_addr()).await;
    let at = At { address: front, ..At::over_udp(&relay) };
    let renewing = async {
        tokio::time::timeout(WAIT, &mut path.held).await.expect("no retry was answered").unwrap();
        // The same key in a new certificate, so the machine's pin still
        // holds: only what the relay's QUIC is set up with changes.
        let shown = relay.shared.showing.now();
        let renewed = rcgen::CertificateParams::new(vec!["relay.invalid".to_string()]).unwrap();
        let renewed = rcgen::CertifiedKey { cert: renewed.self_signed(&first.signing_key).unwrap(), ..first };
        write(&renewed, &certificate, &key);
        let deadline = tokio::time::Instant::now() + WAIT;
        while Arc::ptr_eq(&relay.shared.showing.now(), &shown) {
            assert!(tokio::time::Instant::now() < deadline, "the renewal was never read");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        path.release.take().unwrap().send(()).unwrap();
    };
    let (mut machine, ()) = tokio::join!(ByHand::unproved(&at), renewing);
    machine.say(machine.proof(&TestSigner::generate()));
    let answer = machine.said().await;
    assert!(matches!(answer, Some(FromRelay::Proved { .. })), "{answer:?}");
}

/// A UDP stand-in, on loopback, for the path to a relay that holds back
/// what the machine sends from the moment the relay sent it a QUIC retry
/// until it is told to let it go.
struct HoldingAfterARetry {
    /// Says when the first packet after the retry is held.
    held: oneshot::Receiver<()>,
    /// Lets what is held go, and everything after it.
    release: Option<oneshot::Sender<()>>,
    passing: JoinHandle<()>,
}

impl Drop for HoldingAfterARetry {
    fn drop(&mut self) {
        self.passing.abort();
    }
}

impl HoldingAfterARetry {
    /// The path to `relay`, and where a machine reaches it.
    async fn start(relay: SocketAddr) -> (SocketAddr, HoldingAfterARetry) {
        let front = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let back = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let at = front.local_addr().unwrap();
        let ((holding, held), (release, released)) = (oneshot::channel(), oneshot::channel());
        let passing = tokio::spawn(pass(front, back, relay, holding, released));
        (at, HoldingAfterARetry { held, release: Some(release), passing })
    }
}

/// Pass packets between `front` (the machine's side) and `relay`, holding
/// the machine's back once a retry went to it, until `released`.
async fn pass(
    front: UdpSocket,
    back: UdpSocket,
    relay: SocketAddr,
    holding: oneshot::Sender<()>,
    mut released: oneshot::Receiver<()>,
) {
    let (mut from_machine, mut from_relay) = (vec![0u8; 65536], vec![0u8; 65536]);
    let (mut machine, mut retried, mut held) = (None, false, Some(Vec::new()));
    let mut holding = Some(holding);
    loop {
        tokio::select! {
            Ok((n, from)) = front.recv_from(&mut from_machine) => {
                machine = Some(from);
                match held.as_mut().filter(|_| retried) {
                    Some(held) => {
                        held.push(from_machine[..n].to_vec());
                        holding.take().map(|holding| holding.send(()));
                    }
                    None => drop(back.send_to(&from_machine[..n], relay).await),
                }
            }
            Ok((n, _)) = back.recv_from(&mut from_relay) => {
                retried |= is_a_retry(&from_relay[..n]);
                if let Some(machine) = machine {
                    let _ = front.send_to(&from_relay[..n], machine).await;
                }
            }
            Ok(()) = &mut released, if held.is_some() => {
                for packet in held.take().unwrap() {
                    let _ = back.send_to(&packet, relay).await;
                }
            }
        }
    }
}

/// Whether `packet` is a QUIC version 1 retry: a long header (its first
/// bit) of type 3 (its third and fourth).
fn is_a_retry(packet: &[u8]) -> bool {
    const LONG: u8 = 0x80;
    const RETRY: u8 = 0x30;
    packet.first().is_some_and(|first| first & LONG != 0 && first & RETRY == RETRY)
}

#[tokio::test]
async fn a_key_the_relay_no_longer_shows_is_kept_by_nothing() {
    let scratch = Scratch::new();
    let (relay, certificate, key) = renewable(&scratch).await;
    let first = relay.shared.showing.now().key();
    renew(&relay, &certificate, &key).await;
    assert!(first.upgrade().is_none(), "the first key is still held after the relay showed another");
}
