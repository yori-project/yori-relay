//! What becomes of a place when its holder goes: one that went quiet
//! waits for its machine to take it over for the relay's grace, whether
//! or not it ever took a place over; one whose machine says `Leaving`, or
//! that the relay hung up on for bytes only it could send, ends at once;
//! one that stopped reading keeps its grace, as anyone who dials it can
//! fill its queue; a returning listener and a full key count end a
//! quiet place sooner.

use super::raw_quic::RawQuic;
use super::take_over::listener_with_a_dial;
use crate::by_hand::ByHand;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::until;
use crate::server::Timers;
use std::time::Duration;
use yori_relay_protocol::frame::{FromRelay, ListenRefused, Refused, ToRelay, Wire};
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::link::Carried;
use yori_relay_protocol::major::Major;

#[tokio::test]
async fn a_place_whose_holder_went_silent_waits_for_a_take_over_past_its_silence() {
    let relay = TestRelay::with(None, Timers { silent_for: Duration::from_millis(300), ..Timers::default() }).await;
    let key = TestSigner::generate();
    // A place never taken over, whose machine goes quiet once it listens.
    let mut silent = ByHand::proved(&relay.at_over_udp(), &key).await;
    silent.say(ToRelay::Listen);
    assert_eq!(silent.said().await, Some(FromRelay::Listening));
    assert_eq!(silent.said().await, None, "the silent one was hung up on");
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.listening, counts.quiet), (1, 1, 1), "{counts:?}");

    // Its machine, on another network, takes it over: it still listens.
    let mut back = ByHand::taking_over(&relay.at_over_udp(), &key, &silent.secret.unwrap(), 1).await;
    back.say(ToRelay::Listen);
    assert_eq!(back.said().await, Some(FromRelay::Listening));
    assert_eq!(relay.relay.counts().quiet, 0);
}

#[tokio::test]
async fn a_place_whose_transport_ended_without_leaving_waits_for_a_take_over() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (gone, dial, dialer, dialed) = listener_with_a_dial(&relay, &key).await;
    let secret = gone.secret.unwrap();
    drop(gone);
    until("the place waits to be taken over", || relay.relay.counts().quiet == 1).await;

    let mut back = ByHand::taking_over(&relay.at_over_udp(), &key, &secret, 1).await;
    assert!(dialer.send(dialed, b"still the same dial"));
    assert_eq!(back.packet().await, (dial, b"still the same dial".to_vec()));
}

#[tokio::test]
async fn leaving_ends_the_place_at_once_tells_the_far_ends_and_a_ping_after_it_is_answered_by_hanging_up() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (mut leaving, _dial, mut dialer, dialed) = listener_with_a_dial(&relay, &key).await;

    leaving.say(ToRelay::Leaving);
    leaving.say(ToRelay::Ping);
    assert_eq!(leaving.said().await, None, "the relay hangs up, and the ping after it is never answered");
    assert_eq!(dialer.ended().await, dialed);
    let counts = relay.relay.counts();
    let there = (counts.connections, counts.listening, counts.dials, counts.quiet, counts.left);
    assert_eq!(there, (1, 0, 0, 0, 1), "{counts:?}");
    // Nothing is left to take over.
    let mut late = ByHand::unproved(&relay.at_over_udp()).await;
    late.say(late.proof_taking_over(&key, &leaving.secret.unwrap(), 1));
    assert_eq!(late.said().await, Some(FromRelay::Refused(Refused::NotTakenOver)));
}

#[tokio::test]
async fn what_a_leaving_listener_sent_on_the_stream_before_leaving_reaches_the_far_end_on_the_stream() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (leaving, dial, mut dialer, dialed) = listener_with_a_dial(&relay, &key).await;

    // Its close, then `Leaving`: the relay reads the close first, and
    // passes it on the way it came, where it isn't lost.
    assert!(leaving.send_on_stream(dial, b"its close"));
    leaving.say_after_packets(ToRelay::Leaving);
    assert_eq!(dialer.packet_as_carried().await, (dialed, b"its close".to_vec(), Carried::Stream));
    assert_eq!(dialer.ended().await, dialed);
}

#[tokio::test]
async fn a_holder_hung_up_on_for_a_frame_it_should_never_send_leaves_no_quiet_place() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let mut proving_again = ByHand::proved(&relay.at_over_udp(), &key).await;
    proving_again.say(proving_again.proof(&key));
    assert_eq!(proving_again.said().await, None, "it is hung up on");
    until("its place is gone", || relay.relay.counts().connections == 0).await;
    assert_eq!(relay.relay.counts().quiet, 0);
}

#[tokio::test]
async fn a_holder_hung_up_on_for_bytes_that_are_no_frame_leaves_no_quiet_place() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let mut raw = RawQuic::proved(&relay, &TestSigner::generate()).await;
    raw.writes(&[0, 0, 0, 3, 0xff, 0xff, 0xff]).await;
    until("its place is gone", || relay.relay.counts().connections == 0).await;
    assert_eq!(relay.relay.counts().quiet, 0);
}

#[tokio::test]
async fn a_listener_that_reads_nothing_while_dials_fill_its_queue_keeps_its_place_for_a_take_over() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    // A listener whose network went away: its window for the relay's
    // frames is small, and it reads nothing more once it listens.
    let mut transport = yori_relay_protocol::transport::transport(false).unwrap();
    transport.stream_receive_window(quinn::VarInt::from_u32(1200)).receive_window(quinn::VarInt::from_u32(1200));
    let mut listener = RawQuic::proved_over(&relay, &key, transport, Major::One).await;
    listener.says(ToRelay::Listen).await;
    assert!(matches!(listener.heard().await, Some(Wire::Control(FromRelay::Listening))));

    // Others, who need only its key, dial it and take each dial back:
    // two frames for it each time, far more than its queue takes.
    let to = *key.key().as_bytes();
    let mut dialers = Vec::new();
    for _ in 0..DIALERS {
        let dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
        for ask in 0..DIALS_AT_ONCE {
            dialer.say(ToRelay::Dial { ask, to });
            dialer.say(ToRelay::Cancel { ask });
        }
        dialers.push(dialer);
    }
    until("the relay gives the listener up for not reading", || relay.relay.counts().quiet == 1).await;
    let counts = relay.relay.counts();
    assert_eq!((counts.listening, counts.quiet), (1, 1), "{counts:?}");
}

/// How many machines flood a listener's queue, and how many dials each
/// makes at once (all a place may).
const DIALERS: usize = 16;
const DIALS_AT_ONCE: u32 = 16;

#[tokio::test]
async fn a_listen_while_the_keys_listening_place_waits_listens_and_one_against_a_live_holder_is_refused() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (gone, _dial, mut dialer, dialed) = listener_with_a_dial(&relay, &key).await;
    drop(gone);
    until("the place waits to be taken over", || relay.relay.counts().quiet == 1).await;

    // The machine's daemon, started again, listens on a connection of its
    // own: the quiet place ends as on `Leaving`.
    let mut returned = ByHand::proved(&relay.at_over_udp(), &key).await;
    returned.say(ToRelay::Listen);
    assert_eq!(returned.said().await, Some(FromRelay::Listening));
    assert_eq!(dialer.ended().await, dialed);
    let counts = relay.relay.counts();
    let there = (counts.connections, counts.listening, counts.quiet, counts.listener_back);
    assert_eq!(there, (2, 1, 0, 1), "{counts:?}");

    // Its holder is there: another connection of the key is refused.
    let mut another = ByHand::proved(&relay.at_over_udp(), &key).await;
    another.say(ToRelay::Listen);
    assert_eq!(another.said().await, Some(FromRelay::NotListening(ListenRefused::AlreadyListening)));
}

#[tokio::test]
async fn a_proof_for_a_full_key_count_ends_the_keys_longest_quiet_place_and_the_rest_stay() {
    let relay = &TestRelay::with(Some("[key]\nconnections = 4\n"), Timers::default()).await;
    let key = TestSigner::generate();
    // Four places, each last heard after the one before, all gone quiet.
    let mut secrets = Vec::new();
    for quiet in 1..=4 {
        let place = ByHand::proved(&relay.at_over_udp(), &key).await;
        secrets.push(place.secret.unwrap());
        drop(place);
        until("the place waits to be taken over", || relay.relay.counts().quiet == quiet).await;
    }

    let _fifth = ByHand::proved(&relay.at_over_udp(), &key).await;
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.quiet, counts.quiet_ended_for_key), (4, 3, 1), "{counts:?}");
    // The longest-quiet is gone; the others are still there to take over.
    let mut late = ByHand::unproved(&relay.at_over_udp()).await;
    late.say(late.proof_taking_over(&key, &secrets[0], 1));
    assert_eq!(late.said().await, Some(FromRelay::Refused(Refused::NotTakenOver)));
    for secret in &secrets[1..] {
        ByHand::taking_over(&relay.at_over_udp(), &key, secret, 1).await;
    }
}
