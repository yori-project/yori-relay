//! What stays with a place whichever connection holds it: how fast it may make
//! dials, and that only the connection holding it now acts on it.

use super::super::Holding;
use super::super::proved::Proved;
use crate::by_hand::ByHand;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::until;
use crate::server::Timers;
use std::time::Duration;
use yori_relay_protocol::frame::{DialRefused, FromRelay, PlaceDial, ToRelay};
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::link::{self, Received};

/// How many dials a place may make at once.
const DIALS_AT_ONCE: u32 = 16;

#[tokio::test]
async fn a_take_over_keeps_how_fast_its_place_may_dial() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let nobody = *TestSigner::generate().key().as_bytes();
    let mut old = ByHand::proved(&relay.at_over_udp(), &key).await;
    // Every dial the place may make at once.
    for ask in 0..DIALS_AT_ONCE {
        old.say(ToRelay::Dial { ask, to: nobody });
        assert_eq!(old.said().await, Some(FromRelay::NotDialed { ask, why: DialRefused::NobodyListening }));
    }

    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;
    let mut too_many = 0;
    for ask in DIALS_AT_ONCE..2 * DIALS_AT_ONCE {
        new.say(ToRelay::Dial { ask, to: nobody });
        match new.said().await {
            Some(FromRelay::NotDialed { why: DialRefused::TooManyDials, .. }) => too_many += 1,
            Some(FromRelay::NotDialed { why: DialRefused::NobodyListening, .. }) => {}
            other => panic!("{other:?}"),
        }
    }
    assert!(too_many > 0, "the take-over made {DIALS_AT_ONCE} more dials at once");
}

#[tokio::test]
async fn what_a_connection_says_once_another_holds_its_place_is_refused() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let (key, listener_key) = (TestSigner::generate(), TestSigner::generate());
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.say(ToRelay::Listen);
    assert_eq!(listener.said().await, Some(FromRelay::Listening));
    let old = ByHand::proved(&relay.at_over_udp(), &key).await;
    // What the old connection's task holds the place by.
    let (place, ending) = relay.relay.shared.table.lock().unwrap().holding_of(key.key()).expect("no place");
    let _new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;

    // The old connection's task acts on a frame it read before it heard
    // that the place was taken: a dial.
    let (machine, _relay_end) = tokio::io::duplex(1 << 12);
    let (read, write) = tokio::io::split(machine);
    let link: link::Link<FromRelay, ToRelay> = link::over(read, write, None, yori_relay_protocol::major::Major::One);
    let holding = Holding { id: place, key: key.key(), ending };
    let mut late = Proved::new(relay.relay.shared.clone(), holding, link.sender, "127.0.0.1:9".parse().unwrap());
    let to = *listener_key.key().as_bytes();
    assert!(late.hear(Received::Control(ToRelay::Dial { ask: 7, to })).await.is_break(), "it is hung up on");
    assert_eq!(relay.relay.counts().dials, 0, "the old connection made a dial on the place");
}

#[tokio::test]
async fn a_take_over_is_told_its_places_dials_as_they_are_and_not_one_ended_while_its_holder_was_away() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let (key, listener_key) = (TestSigner::generate(), TestSigner::generate());
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.say(ToRelay::Listen);
    assert_eq!(listener.said().await, Some(FromRelay::Listening));
    let mut old = ByHand::proved(&relay.at_over_udp(), &key).await;
    old.say(ToRelay::Dial { ask: 1, to: *listener_key.key().as_bytes() });
    let Some(FromRelay::Arrived { dial: there, .. }) = listener.said().await else { panic!("no dial arrived") };
    listener.say(ToRelay::Accept { dial: there });
    let Some(FromRelay::Dialed { ask: 1, dial }) = old.said().await else { panic!("not dialed") };

    // While the machine is away, the listener ends the dial: the word goes
    // to the old connection, and is lost with it.
    listener.say(ToRelay::HangUp { dial: there });
    until("the dial is gone", || relay.relay.counts().dials == 0).await;
    let new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;
    assert!(new.place.is_empty(), "{:?} still said to be there, {dial:?} among them", new.place);
}

#[tokio::test]
async fn a_dial_asked_for_and_not_yet_open_when_its_place_is_taken_over_is_answered_to_the_new_holder() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let (key, listener_key) = (TestSigner::generate(), TestSigner::generate());
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.say(ToRelay::Listen);
    assert_eq!(listener.said().await, Some(FromRelay::Listening));
    let old = ByHand::proved(&relay.at_over_udp(), &key).await;
    old.say(ToRelay::Dial { ask: 4, to: *listener_key.key().as_bytes() });
    let Some(FromRelay::Arrived { dial: there, .. }) = listener.said().await else { panic!("no dial arrived") };

    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;
    let [PlaceDial::Asked { ask: 4, dial, open: false }] = new.place[..] else { panic!("{:?}", new.place) };
    listener.say(ToRelay::Accept { dial: there });
    assert_eq!(new.said().await, Some(FromRelay::Dialed { ask: 4, dial }));
}

#[tokio::test]
async fn a_dial_asked_for_before_a_take_over_is_given_up_in_time_after_it() {
    let relay =
        TestRelay::with(None, Timers { accepted_within: Duration::from_millis(300), ..Timers::default() }).await;
    let (key, listener_key) = (TestSigner::generate(), TestSigner::generate());
    let mut listener = ByHand::proved(&relay.at_over_udp(), &listener_key).await;
    listener.say(ToRelay::Listen);
    assert_eq!(listener.said().await, Some(FromRelay::Listening));
    let old = ByHand::proved(&relay.at_over_udp(), &key).await;
    old.say(ToRelay::Dial { ask: 4, to: *listener_key.key().as_bytes() });
    let Some(FromRelay::Arrived { dial: there, .. }) = listener.said().await else { panic!("no dial arrived") };

    // The listener never accepts it: it is given up, the new holder told.
    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;
    assert_eq!(new.said().await, Some(FromRelay::NotDialed { ask: 4, why: DialRefused::NoAnswer }));
    assert_eq!(listener.said().await, Some(FromRelay::Ended { dial: there }));
}

#[tokio::test]
async fn leaving_said_once_another_holds_the_place_changes_nothing() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let (old, dial, dialer, dialed) = super::take_over::listener_with_a_dial(&relay, &key).await;
    // What the old connection's task holds the place by.
    let (place, ending) = relay.relay.shared.table.lock().unwrap().holding_of(key.key()).expect("no place");
    let mut new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;

    // The old connection's task acts on a `Leaving` it read before it
    // heard that the place was taken.
    let (machine, _relay_end) = tokio::io::duplex(1 << 12);
    let (read, write) = tokio::io::split(machine);
    let link: link::Link<FromRelay, ToRelay> = link::over(read, write, None, yori_relay_protocol::major::Major::One);
    let holding = Holding { id: place, key: key.key(), ending };
    let mut late = Proved::new(relay.relay.shared.clone(), holding, link.sender, "127.0.0.1:9".parse().unwrap());
    assert!(late.hear(Received::Control(ToRelay::Leaving)).await.is_break(), "it is hung up on");
    let counts = relay.relay.counts();
    assert_eq!((counts.listening, counts.dials, counts.left), (1, 1, 0), "{counts:?}");
    assert!(dialer.send(dialed, b"still the new holder's"));
    assert_eq!(new.packet().await, (dial, b"still the new holder's".to_vec()));
}
