//! Proving a key: a connection that
//! proved none can't listen, dial, accept or send, over UDP or TCP; a
//! proof by another key, made on another connection or in another
//! session, or for another relay is refused, over UDP and TCP alike; and
//! none of it reaches the machines that are there. A proof listing
//! capabilities past their bounds is refused.

use super::raw_quic::RawQuic;
use crate::by_hand::ByHand;
use crate::by_hand::certificates::NAME;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::server::Timers;
use yori_relay_protocol::capabilities::{Capabilities, LONGEST, MOST};
use yori_relay_protocol::frame::{DialId, FromRelay, Refused, ToRelay};
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::proof::KnownAs;

#[tokio::test]
async fn a_connection_that_proved_no_key_can_neither_listen_nor_dial_nor_send() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let listener_key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.listen().await.unwrap();
    let to = *listener_key.key().as_bytes();

    for at in [relay.at_over_udp(), relay.at_over_tcp()] {
        let firsts = [
            ToRelay::Listen,
            ToRelay::Dial { ask: 1, to },
            ToRelay::Cancel { ask: 1 },
            ToRelay::Accept { dial: DialId(0) },
            ToRelay::HangUp { dial: DialId(0) },
            ToRelay::Ping,
        ];
        for first in firsts {
            let mut stranger = ByHand::unproved(&at).await;
            stranger.say(first.clone());
            assert_eq!(stranger.said().await, Some(FromRelay::Refused(Refused::NotProved)), "{first:?}");
            assert_eq!(stranger.said().await, None, "then it is hung up on: {first:?}");
        }
        // A packet before any proof.
        let mut stranger = ByHand::unproved(&at).await;
        assert!(stranger.send(DialId(0), b"hello"));
        stranger.say(ToRelay::Ping);
        assert_eq!(stranger.said().await, Some(FromRelay::Refused(Refused::NotProved)));
    }

    // None of it reached the listener, or took its place: the next thing
    // it hears is a dial from a machine that proved its key.
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.listening, counts.dials, counts.packets), (1, 1, 0, 0), "{counts:?}");
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    dialer.dial(listener_key.key());
    let (arrived, _) = listener.arrived().await;
    let dial = dialer.dialed().await.unwrap();
    assert!(dialer.send(dial, b"proved"));
    assert_eq!(listener.packet().await, (arrived, b"proved".to_vec()));
}

#[tokio::test]
async fn a_proof_by_another_key_is_refused() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let (mine, theirs) = (TestSigner::generate(), TestSigner::generate());
    let mut stranger = ByHand::unproved(&relay.at_over_udp()).await;
    // Their public key, which anyone may know, under my signature.
    let signature = stranger.signature(&mine, &stranger.challenge.nonce, &stranger.relay);
    let known = stranger.relay.clone();
    let key = *theirs.key().as_bytes();
    stranger.say(ToRelay::Prove {
        key,
        relay: known,
        signature,
        takes_over: None,
        capabilities: Capabilities::default(),
    });
    assert_eq!(stranger.said().await, Some(FromRelay::Refused(Refused::NotProved)));
    assert_eq!(stranger.said().await, None);
    assert_eq!(relay.relay.counts().connections, 0);
}

#[tokio::test]
async fn a_proof_made_on_one_connection_is_no_proof_on_another() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let mut first = ByHand::unproved(&relay.at_over_udp()).await;
    assert_ne!(first.challenge.nonce, ByHand::unproved(&relay.at_over_udp()).await.challenge.nonce);

    // The first connection's proof, whole, played on another, over UDP
    // and over TCP.
    for at in [relay.at_over_udp(), relay.at_over_tcp()] {
        let mut second = ByHand::unproved(&at).await;
        second.say(first.proof(&key));
        assert_eq!(second.said().await, Some(FromRelay::Refused(Refused::NotProved)));
    }
    // Another connection's own challenge signed with the first's
    // session: what someone who ended the machine's TLS for this relay and
    // passed the challenge on to the key's holder would get back.
    let mut third = ByHand::unproved(&relay.at_over_udp()).await;
    let signature = first.signature(&key, &third.challenge.nonce, &first.relay);
    let known = first.relay.clone();
    third.say(ToRelay::Prove {
        key: *key.key().as_bytes(),
        relay: known,
        signature,
        takes_over: None,
        capabilities: Capabilities::default(),
    });
    assert_eq!(third.said().await, Some(FromRelay::Refused(Refused::NotProved)));

    // On its own connection the proof is taken.
    first.say(first.proof(&key));
    assert!(matches!(first.said().await, Some(FromRelay::Proved { .. })));
}

#[tokio::test]
async fn a_proof_for_another_relay_is_refused_and_one_for_this_relays_name_is_taken() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    for at in [relay.at_over_udp(), relay.at_over_tcp()] {
        // Signed for another relay, said as that one or as this one.
        let others = [KnownAs::Pin([7; 32]), KnownAs::Name("other.invalid".into())];
        for other in others {
            for said in [other.clone(), at.known_as()] {
                let mut elsewhere = ByHand::unproved(&at).await;
                let signature = elsewhere.signature(&key, &elsewhere.challenge.nonce, &other);
                let key = *key.key().as_bytes();
                elsewhere.say(ToRelay::Prove {
                    key,
                    relay: said.clone(),
                    signature,
                    takes_over: None,
                    capabilities: Capabilities::default(),
                });
                let answer = elsewhere.said().await;
                assert_eq!(answer, Some(FromRelay::Refused(Refused::NotProved)), "{other:?} said as {said:?}");
            }
        }
        // The name its certificate is for, as a machine that checks it
        // against trusted roots knows it.
        let mut named = ByHand::unproved(&at).await;
        named.relay = KnownAs::Name(NAME.into());
        named.say(named.proof(&key));
        assert!(matches!(named.said().await, Some(FromRelay::Proved { .. })));
    }
}

#[tokio::test]
async fn over_tcp_too_a_proof_made_in_another_session_is_refused() {
    // What a proxy that ends the machine's TLS would pass on: the relay's
    // challenge on its own connection, answered by the key's holder in the
    // session the holder has with the proxy.
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let holders = ByHand::unproved(&relay.at_over_tcp()).await;
    let mut proxys = ByHand::unproved(&relay.at_over_tcp()).await;
    let signature = holders.signature(&key, &proxys.challenge.nonce, &holders.relay);
    let known = holders.relay.clone();
    let proved = *key.key().as_bytes();
    proxys.say(ToRelay::Prove {
        key: proved,
        relay: known,
        signature,
        takes_over: None,
        capabilities: Capabilities::default(),
    });
    assert_eq!(proxys.said().await, Some(FromRelay::Refused(Refused::NotProved)));
    // On its own connection, in its own session, it is taken.
    let mut own = ByHand::unproved(&relay.at_over_tcp()).await;
    own.say(own.proof(&key));
    assert!(matches!(own.said().await, Some(FromRelay::Proved { .. })));
}

#[tokio::test]
async fn a_proof_listing_capabilities_within_their_bounds_is_taken_whatever_they_are_and_they_are_kept() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let most = Capabilities::new((0..MOST).map(|i| format!("{i:x>LONGEST$}"))).unwrap();
    for at in [relay.at_over_udp(), relay.at_over_tcp()] {
        let signer = TestSigner::generate();
        let mut newer = ByHand::unproved(&at).await;
        let ToRelay::Prove { key, relay: known, signature, .. } = newer.proof(&signer) else { unreachable!() };
        newer.say(ToRelay::Prove { key, relay: known, signature, takes_over: None, capabilities: most.clone() });
        assert!(matches!(newer.said().await, Some(FromRelay::Proved { .. })));
        let kept = relay.relay.shared.table.lock().unwrap().capabilities_of(signer.key());
        assert_eq!(kept, Some(most.clone()), "what its machine can do, kept with its place");
    }
}

#[tokio::test]
async fn a_proof_listing_capabilities_past_their_bounds_is_refused() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let past = [vec!["x".repeat(LONGEST + 1)], (0..=MOST).map(|i| i.to_string()).collect()];
    for capabilities in past {
        let mut raw = RawQuic::unproved(&relay, yori_relay_protocol::major::Major::One).await;
        let proof = raw.proof(&relay, &key);
        raw.says_proof_listing(proof, &capabilities).await;
        let answer = raw.heard().await;
        assert_eq!(answer, Some(yori_relay_protocol::frame::Wire::Control(FromRelay::Refused(Refused::NotProved))));
    }
}

#[tokio::test]
async fn proving_again_ends_the_connection() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let mut machine = ByHand::proved(&relay.at_over_udp(), &key).await;
    machine.say(machine.proof(&key));
    assert_eq!(machine.said().await, None);
}
