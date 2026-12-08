//! Taking over a place from a new network: a connection that proves the same
//! key and the old connection's secret holds its place from then on, and the
//! old one is hung up on; one with another key, another secret, or a secret
//! from another relay is refused and changes nothing; of two take-overs of one
//! place by one number, only one is taken; and a take-over whose connection is
//! lost before it holds its secret leaves the place quiet, for a while, for
//! one with the secret before.

use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::{WAIT, until};
use crate::by_hand::{At, ByHand};
use crate::server::Timers;
use std::time::Duration;
use yori_relay_protocol::frame::{DialId, FromRelay, Refused, ToRelay};
use yori_relay_protocol::key::Signer as _;

/// A listener of `key`'s at `relay` with a dial from another machine:
/// the listener, the dial's number at it, the dialer and the dial's
/// number there.
pub(super) async fn listener_with_a_dial(relay: &TestRelay, key: &TestSigner) -> (ByHand, DialId, ByHand, DialId) {
    let mut listener = ByHand::proved(&relay.at_over_udp(), key).await;
    listener.listen().await.unwrap();
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    dialer.dial(key.key());
    let (dial, _) = listener.arrived().await;
    let dialed = dialer.dialed().await.unwrap();
    (listener, dial, dialer, dialed)
}

#[tokio::test]
async fn a_take_over_holds_the_place_its_dials_go_on_and_the_old_connection_is_hung_up_on() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (mut old, dial, mut dialer, dialed) = listener_with_a_dial(&relay, &key).await;
    let secret = old.secret.unwrap();

    // Over TCP this time, as from a network that lets only that out.
    let mut new = ByHand::taking_over(&relay.at_over_tcp(), &key, &secret, 1).await;
    assert_eq!(old.said().await, None, "the old connection is hung up on");
    assert_ne!(new.secret, Some(secret), "the place has a secret of its own now");
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.listening, counts.dials, counts.taken_over), (2, 1, 1, 1), "{counts:?}");

    // The dial goes on, by the same numbers, both ways.
    assert!(dialer.send(dialed, b"to the new network"));
    let packet = new.packet().await;
    assert_eq!(packet, (dial, b"to the new network".to_vec()));
    assert!(new.send(dial, b"back"));
    assert_eq!(dialer.packet().await, (dialed, b"back".to_vec()));
    // It still listens: another machine's dial arrives there.
    let mut other = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    other.dial(key.key());
    assert!(matches!(new.said().await, Some(FromRelay::Arrived { .. })));
}

#[tokio::test]
async fn a_take_over_with_another_key_or_secret_or_at_another_relay_is_refused_and_changes_nothing() {
    let (relay, elsewhere) =
        (TestRelay::with(None, Timers::default()).await, TestRelay::with(None, Timers::default()).await);
    let key = TestSigner::generate();
    let (mut old, dial, dialer, dialed) = listener_with_a_dial(&relay, &key).await;
    let secret = old.secret.unwrap();
    // The secret of another place of the key, gone now.
    let mut another = ByHand::proved(&relay.at_over_udp(), &key).await;
    another.say(ToRelay::Leaving);
    assert_eq!(another.said().await, None, "the relay hangs up on it");
    let another_secret = another.secret.unwrap();
    let another_key = TestSigner::generate();

    let tries = [
        (relay.at_over_udp(), &another_key, secret),
        (relay.at_over_udp(), &key, another_secret),
        (elsewhere.at_over_udp(), &key, secret),
    ];
    for (at, key, secret) in tries {
        let mut taking = ByHand::unproved(&at).await;
        taking.say(taking.proof_taking_over(key, &secret, 1));
        assert_eq!(taking.said().await, Some(FromRelay::Refused(Refused::NotTakenOver)));
        assert_eq!(taking.said().await, None, "then it is hung up on");
    }
    // The old connection holds its place as before.
    assert!(dialer.send(dialed, b"still here"));
    assert_eq!(old.packet().await, (dial, b"still here".to_vec()));
    assert_eq!(relay.relay.counts().taken_over, 0);
}

#[tokio::test]
async fn of_two_take_overs_of_one_place_by_one_number_only_one_is_taken_and_only_a_later_number_takes_it_after() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (old, _dial, _dialer, _dialed) = listener_with_a_dial(&relay, &key).await;
    let secret = old.secret.unwrap();
    let mut first = ByHand::unproved(&relay.at_over_udp()).await;
    let mut second = ByHand::unproved(&relay.at_over_udp()).await;
    first.say(first.proof_taking_over(&key, &secret, 1));
    second.say(second.proof_taking_over(&key, &secret, 1));
    let answers = [first.said().await, second.said().await];
    let taken = answers.iter().filter(|answer| matches!(answer, Some(FromRelay::Proved { .. }))).count();
    let refused = answers.iter().filter(|answer| **answer == Some(FromRelay::Refused(Refused::NotTakenOver))).count();
    assert_eq!((taken, refused), (1, 1), "{answers:?}");
    assert_eq!(relay.relay.counts().taken_over, 1);

    // Neither says it holds its secret: a later number takes the place
    // with the secret before, and an earlier one, come late, never does.
    ByHand::taking_over(&relay.at_over_udp(), &key, &secret, 2).await;
    let mut late = ByHand::unproved(&relay.at_over_udp()).await;
    late.say(late.proof_taking_over(&key, &secret, 1));
    assert_eq!(late.said().await, Some(FromRelay::Refused(Refused::NotTakenOver)));
    assert_eq!(relay.relay.counts().taken_over, 2);
}

#[tokio::test]
async fn a_take_over_lost_before_it_holds_its_secret_leaves_the_place_for_one_with_the_secret_before() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (old, dial, mut dialer, dialed) = listener_with_a_dial(&relay, &key).await;
    let secret = old.secret.unwrap();

    // The relay hands the place over, and the connection is lost before
    // its machine heard `Proved` (read here, and never said to hold).
    drop(ByHand::taking_over(&relay.at_over_udp(), &key, &secret, 1).await);
    until("the place waits to be taken over", || relay.relay.counts().quiet == 1).await;
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.listening, counts.dials), (2, 1, 1), "{counts:?}");

    // The machine takes it over with the secret it holds, the one before.
    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &secret, 2).await;
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.listening, counts.dials, counts.quiet), (2, 1, 1, 0), "{counts:?}");
    assert!(dialer.send(dialed, b"to where it is now"));
    assert_eq!(new.packet().await, (dial, b"to where it is now".to_vec()));
    assert!(new.send(dial, b"and back"));
    assert_eq!(dialer.packet().await, (dialed, b"and back".to_vec()));
}

#[tokio::test]
async fn once_its_new_holder_holds_its_secret_the_secret_before_takes_the_place_no_more() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (old, dial, dialer, dialed) = listener_with_a_dial(&relay, &key).await;
    let secret = old.secret.unwrap();
    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &secret, 1).await;
    new.holds_its_secret().await;

    let mut stale = ByHand::unproved(&relay.at_over_udp()).await;
    stale.say(stale.proof_taking_over(&key, &secret, 2));
    assert_eq!(stale.said().await, Some(FromRelay::Refused(Refused::NotTakenOver)));
    // The secret it holds takes it.
    let mut next = ByHand::taking_over(&relay.at_over_udp(), &key, &new.secret.unwrap(), 2).await;
    assert!(dialer.send(dialed, b"still the same dial"));
    assert_eq!(next.packet().await, (dial, b"still the same dial".to_vec()));
}

#[tokio::test]
async fn a_quiet_place_is_given_up_after_the_relays_grace() {
    let relay = TestRelay::with(None, Timers { place_grace: Duration::from_millis(500), ..Timers::default() }).await;
    let key = TestSigner::generate();
    let mut old = ByHand::proved(&relay.at_over_udp(), &key).await;
    old.say(ToRelay::Listen);
    assert_eq!(old.said().await, Some(FromRelay::Listening));

    drop(ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await);
    until("the place waits to be taken over", || relay.relay.counts().quiet == 1).await;
    until("the place is given up", || relay.relay.counts().connections == 0).await;
    let counts = relay.relay.counts();
    assert_eq!((counts.listening, counts.quiet), (0, 0), "{counts:?}");
}

#[tokio::test]
async fn a_place_taken_over_ends_when_its_new_holder_leaves() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (old, _dial, mut dialer, dialed) = listener_with_a_dial(&relay, &key).await;
    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;
    new.holds_its_secret().await;
    new.say(ToRelay::Leaving);
    assert_eq!(dialer.ended().await, dialed);
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.listening, counts.dials), (1, 0, 0), "{counts:?}");
}

#[tokio::test]
async fn a_quiet_place_counts_among_its_last_holders_addresss_proved() {
    let relay = &TestRelay::with(Some("[address]\nproved = 2\n"), Timers::default()).await;
    let key = TestSigner::generate();
    let mut old = ByHand::proved(&relay.at_over_udp(), &key).await;
    drop(ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await);
    assert_eq!(old.said().await, None, "the old connection is hung up on");
    until("the place waits to be taken over", || relay.relay.counts().quiet == 1).await;

    // The quiet place keeps its slot among the address's proved: one more
    // proof from there is all it may have.
    let _another = proved_once_there_is_room(&relay.at_over_udp(), &TestSigner::generate()).await;
    let mut third = ByHand::unproved(&relay.at_over_udp()).await;
    third.say(third.proof(&TestSigner::generate()));
    assert_eq!(third.said().await, Some(FromRelay::Refused(Refused::TooManyFromAddress)));
}

/// A connection by hand from `at` that proved `key`, once the relay has
/// room for its proof: the connection a take-over ended may take a moment
/// to give its slot back.
async fn proved_once_there_is_room(at: &At, key: &TestSigner) -> ByHand {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let mut connection = ByHand::unproved(at).await;
        connection.say(connection.proof(key));
        match connection.said().await {
            Some(FromRelay::Proved { .. }) => return connection,
            Some(FromRelay::Refused(Refused::TooManyFromAddress)) => {}
            other => panic!("{other:?}"),
        }
        assert!(tokio::time::Instant::now() < deadline, "never let in");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_take_over_from_a_range_at_its_proved_limit_takes_its_places_slot_there() {
    // #243: a machine coming back to its own place from the range it held
    // it from (a NAT that gave it another port) was refused as one too many
    // from there, its own place holding the range's last slot. It takes
    // that slot over with the place; anyone else from there is still
    // turned away.
    let relay = &TestRelay::with(Some("[address]\nproved = 1\n"), Timers::default()).await;
    let key = TestSigner::generate();
    let old = ByHand::proved(&relay.at_over_udp(), &key).await;
    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;
    new.holds_its_secret().await;
    let mut stranger = ByHand::unproved(&relay.at_over_udp()).await;
    stranger.say(stranger.proof(&TestSigner::generate()));
    assert_eq!(stranger.said().await, Some(FromRelay::Refused(Refused::TooManyFromAddress)));
    until("the stranger told why is gone", || relay.relay.counts().connections == 1).await;
    let counts = relay.relay.counts();
    assert_eq!((counts.quiet, counts.taken_over), (0, 1), "the place held once: {counts:?}");
}

#[tokio::test]
async fn a_take_over_from_a_full_range_that_proves_no_place_frees_nothing_there() {
    let relay = &TestRelay::with(Some("[address]\nproved = 1\n"), Timers::default()).await;
    let key = TestSigner::generate();
    let mut old = ByHand::proved(&relay.at_over_udp(), &key).await;
    let mut claiming = ByHand::unproved(&relay.at_over_udp()).await;
    let not_its = yori_relay_protocol::take_over::Secret::new().unwrap();
    claiming.say(claiming.proof_taking_over(&key, &not_its, 1));
    assert_eq!(claiming.said().await, Some(FromRelay::Refused(Refused::TooManyFromAddress)));
    old.say(ToRelay::Ping);
    assert!(matches!(old.said().await, Some(FromRelay::Pong { .. })), "the place's holder lost its slot");
}
