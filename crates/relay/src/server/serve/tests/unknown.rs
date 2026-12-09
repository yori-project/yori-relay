//! Control frames of kinds this relay doesn't know: from a proved machine
//! holding its place, each is charged its length against its key's rate,
//! counted and answered `NotUnderstood`, and the connection goes on; from one
//! whose place another holds, or before a proof, it is what anything else is
//! there. A frame of a kind the relay knows that can't be read still ends the
//! connection. Each holds in every major, the kind told as that major
//! numbers it.

use super::super::Holding;
use super::super::proved::Proved;
use super::raw_quic::RawQuic;
use crate::by_hand::ByHand;
use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::server::Timers;
use yori_relay_protocol::frame::{FromRelay, Refused, ToRelay, Wire};
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::link::{self, Received};
use yori_relay_protocol::major::{Major, SPOKEN};

/// A control frame in `major` of a kind one past a machine's last,
/// `length` bytes in all, and that kind as `major` numbers it.
fn unknown_kind(major: Major, length: usize) -> (Vec<u8>, u32) {
    match major {
        Major::Legacy => {
            let mut frame = vec![0, 9];
            frame.resize(length, 0xa5);
            (frame, 9)
        }
        Major::One => {
            // A `RelayFrame` whose control frame is a `ToRelay` of field 10,
            // its message `fill` bytes, each length a varint of 2 bytes.
            let fill = length - 6;
            let two_bytes = |n: usize| [u8::try_from(n & 0x7f).unwrap() | 0x80, u8::try_from(n >> 7).unwrap()];
            let mut frame = [&[0x0a][..], &two_bytes(fill + 3), &[10 << 3 | 2], &two_bytes(fill)].concat();
            frame.resize(length, 0xa5);
            (frame, 10)
        }
    }
}

/// A dial with neither of its fields, in `major`: a frame of a kind the
/// relay knows that can't be read.
fn unreadable_dial(major: Major) -> &'static [u8] {
    match major {
        Major::Legacy => &[0, 2],
        // A `RelayFrame` whose control frame is a `ToRelay` of an empty
        // dial (field 3).
        Major::One => &[0x0a, 0x02, 3 << 3 | 2, 0x00],
    }
}

#[tokio::test]
async fn a_frame_of_an_unknown_kind_is_charged_its_length_counted_and_answered_and_the_connection_goes_on() {
    for major in SPOKEN {
        // A key's burst holds less than the frame and what every frame costs.
        let limits = "[key]\nbytes_per_second = 1200\nburst_bytes = 1200\n";
        let relay = TestRelay::with(Some(limits), Timers::default()).await;
        let mut raw = RawQuic::proved_in(&relay, &TestSigner::generate(), major).await;
        let (frame, kind) = unknown_kind(major, 1200);
        raw.says_bytes(&frame).await;
        raw.says(ToRelay::Ping).await;
        let limiting = raw.heard().await;
        assert_eq!(limiting, Some(Wire::Control(FromRelay::Limiting)), "{major:?}: it wasn't charged its length");
        assert_eq!(raw.heard().await, Some(Wire::Control(FromRelay::NotUnderstood { kind })), "{major:?}");
        assert!(matches!(raw.heard().await, Some(Wire::Control(FromRelay::Pong { .. }))));
        let counts = relay.relay.counts();
        assert_eq!((counts.unknown, counts.connections, counts.refused), (1, 1, 0), "{major:?}: {counts:?}");
    }
}

#[tokio::test]
async fn a_frame_of_an_unknown_kind_from_a_connection_whose_place_was_taken_over_is_hung_up_on() {
    let relay = TestRelay::with(None, Timers::default()).await;
    let key = TestSigner::generate();
    let old = ByHand::proved(&relay.at_over_udp(), &key).await;
    // What the old connection's task holds the place by.
    let (place, ending) = relay.relay.shared.table.lock().unwrap().holding_of(key.key()).expect("no place");
    let _new = ByHand::taking_over(&relay.at_over_udp(), &key, &old.secret.unwrap(), 1).await;

    // The old connection's task reads one before it heard that the place
    // was taken.
    let (machine, _relay_end) = tokio::io::duplex(1 << 12);
    let (read, write) = tokio::io::split(machine);
    let link: link::Link<FromRelay, ToRelay> = link::over(read, write, None, Major::One);
    let holding = Holding { id: place, key: key.key(), ending };
    let mut late = Proved::new(relay.relay.shared.clone(), holding, link.sender, "127.0.0.1:9".parse().unwrap());
    assert!(late.hear(Received::Unknown { kind: 9, length: 2 }).await.is_break(), "it is hung up on");
    assert_eq!(relay.relay.counts().unknown, 0, "it was answered");
}

#[tokio::test]
async fn a_frame_of_an_unknown_kind_before_a_proof_is_refused_as_no_proof() {
    let relay = TestRelay::with(None, Timers::default()).await;
    for major in SPOKEN {
        let mut raw = RawQuic::unproved(&relay, major).await;
        raw.says_bytes(&unknown_kind(major, 200).0).await;
        assert_eq!(raw.heard().await, Some(Wire::Control(FromRelay::Refused(Refused::NotProved))), "{major:?}");
        assert_eq!(raw.heard().await, None, "{major:?}: then it is hung up on");
    }
}

#[tokio::test]
async fn a_frame_of_a_known_kind_that_cant_be_read_ends_the_connection() {
    let relay = TestRelay::with(None, Timers::default()).await;
    for major in SPOKEN {
        let mut raw = RawQuic::proved_in(&relay, &TestSigner::generate(), major).await;
        raw.says_bytes(unreadable_dial(major)).await;
        assert_eq!(raw.heard().await, None, "{major:?}");
        assert_eq!(relay.relay.counts().unknown, 0, "{major:?}");
    }
}
