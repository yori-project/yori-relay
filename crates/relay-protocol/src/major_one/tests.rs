//! Major 1 held to its golden bytes, `golden/0.2.0/` (written from this
//! build with `YORI_GOLDEN=write`, then every later build is held to them),
//! and to what its frames must hold.

use super::m1;
use crate::capabilities::{Capabilities, LONGEST, MOST};
use crate::frame::{
    Coded, Decoded, DialId, DialRefused, FromRelay, ListenRefused, MAX_FRAME, MAX_PACKET, MAX_PLACE_DIALS, PlaceDial,
    Refused, ToRelay, Wire, place_said,
};
use crate::golden::GoldenFolder;
use crate::link::Received;
use crate::link::written::{read, written};
use crate::major::Major;
use crate::proof::KnownAs;
use crate::samples::{self, MACHINE_PACKET, RELAY_PACKET, packet, v6};
use bytes::Bytes;
use prost::Message as _;

fn golden() -> GoldenFolder {
    GoldenFolder::of("0.2.0")
}

/// Two capabilities, as a list of two.
fn two() -> Capabilities {
    Capabilities::new(["first-capability", "second-capability"]).unwrap()
}

/// Capabilities at their bounds: the most names, each the longest.
fn most() -> Capabilities {
    Capabilities::new((0..MOST).map(|i| format!("{i:x>LONGEST$}"))).unwrap()
}

#[tokio::test]
async fn a_live_link_in_major_one_writes_and_reads_every_frame_as_its_golden_bytes() {
    for (name, frame) in samples::to_relay(&two()) {
        let bytes = written(Major::One, |sender| sender.control(frame.clone())).await;
        golden().check(&format!("to_relay/{name}.bin"), &bytes);
        assert_eq!(read::<ToRelay>(Major::One, bytes).await, Received::Control(frame), "{name}");
    }
    for (name, frame) in samples::from_relay(&two()) {
        let bytes = written(Major::One, |sender| sender.control(frame.clone())).await;
        golden().check(&format!("from_relay/{name}.bin"), &bytes);
        assert_eq!(read::<FromRelay>(Major::One, bytes).await, Received::Control(frame), "{name}");
    }
    let to = written::<ToRelay>(Major::One, |sender| assert!(sender.packet(MACHINE_PACKET, &packet()))).await;
    golden().check("to_relay/Packet.bin", &to);
    let to_read = Received::Packet(MACHINE_PACKET, Bytes::from(packet()), crate::link::Carried::Stream);
    assert_eq!(read::<ToRelay>(Major::One, to).await, to_read);
    let from = written::<FromRelay>(Major::One, |sender| assert!(sender.packet(RELAY_PACKET, &packet()))).await;
    golden().check("from_relay/Packet.bin", &from);
    let from_read = Received::Packet(RELAY_PACKET, Bytes::from(packet()), crate::link::Carried::Stream);
    assert_eq!(read::<FromRelay>(Major::One, from).await, from_read);
}

#[test]
fn every_kind_at_its_biggest_fits_a_frame() {
    let longest_name = KnownAs::Name("n".repeat(253));
    let biggest_proofs = samples::to_relay(&most()).into_iter().map(|(_, frame)| match frame {
        ToRelay::Prove { key, signature, takes_over, capabilities, .. } => {
            ToRelay::Prove { key, relay: longest_name.clone(), signature, takes_over, capabilities }
        }
        other => other,
    });
    for frame in biggest_proofs {
        let size = ToRelay::encode(Wire::Control(frame.clone()), Major::One).unwrap().len();
        assert!(size <= MAX_FRAME, "{frame:?}: {size}");
    }
    for (name, frame) in samples::from_relay(&most()) {
        let size = FromRelay::encode(Wire::Control(frame), Major::One).unwrap().len();
        assert!(size <= MAX_FRAME, "{name}: {size}");
    }
    let packet = Wire::<ToRelay>::Packet { dial: DialId(u32::MAX), packet: Bytes::from(vec![0xff; MAX_PACKET]) };
    let size = ToRelay::encode(packet, Major::One).unwrap().len();
    assert!(size <= MAX_FRAME, "a packet: {size}");
}

#[test]
fn a_place_is_split_by_encoded_size_and_none_of_its_frames_passes_the_limit() {
    let biggest = PlaceDial::Arrived { dial: DialId(u32::MAX), address: v6(), open: true };
    let dials = vec![biggest; MAX_PLACE_DIALS];
    let said = place_said(true, &dials, Major::One);
    let mut heard = Vec::new();
    for (at, frame) in said.iter().enumerate() {
        let FromRelay::Place { listening: true, dials, more } = frame else { panic!("{frame:?}") };
        assert_eq!(*more, at + 1 < said.len());
        heard.extend(dials.iter().cloned());
        let size = FromRelay::encode(Wire::Control(frame.clone()), Major::One).unwrap().len();
        assert!(size <= MAX_FRAME, "frame {at}: {size}");
    }
    assert_eq!(heard, dials, "every dial, in order");
    // Each frame as full as it goes: about 30 of the biggest dials.
    assert!(said.len() <= MAX_PLACE_DIALS.div_ceil(30), "{} frames", said.len());
    assert_eq!(place_said(false, &[], Major::One), [FromRelay::Place { listening: false, dials: vec![], more: false }]);
}

#[test]
fn a_place_of_the_most_dials_of_every_size_fills_each_frame_but_its_last_to_the_limit() {
    let addresses = [samples::v4(), v6(), "10.0.0.1:1".parse().unwrap()];
    let mixed: Vec<PlaceDial> = (0..MAX_PLACE_DIALS)
        .map(|at| {
            let (number, open) = (u32::try_from(at).unwrap() * 4_000_037, at % 3 == 0);
            match at % 4 {
                0 => PlaceDial::Asked { ask: number, dial: DialId(!number), open },
                _ => PlaceDial::Arrived { dial: DialId(number), address: addresses[at % 3], open },
            }
        })
        .collect();
    // The smallest dial, a few bytes: a frame of them is full to within
    // one, so a size counted a byte wrong anywhere shows.
    let smallest = vec![PlaceDial::Asked { ask: 0, dial: DialId(0), open: false }; MAX_PLACE_DIALS];
    for (listening, dials) in [(true, &mixed), (false, &mixed), (true, &smallest), (false, &smallest)] {
        let chunks = super::place_chunks(listening, dials);
        assert_eq!(chunks.concat(), *dials, "every dial, in order");
        let size = |dials: &[PlaceDial]| {
            let place = FromRelay::Place { listening, dials: dials.to_vec(), more: true };
            FromRelay::encode(Wire::Control(place), Major::One).unwrap().len()
        };
        let mut start = 0;
        for chunk in &chunks {
            let end = start + chunk.len();
            assert!(size(chunk) <= MAX_FRAME, "{} bytes", size(chunk));
            if end < dials.len() {
                assert!(size(&dials[start..=end]) > MAX_FRAME, "the next dial fitted too, at {end}");
            }
            start = end;
        }
    }
}

/// A `RelayFrame` holding `control`, a control frame's bytes.
fn relay_frame(control: Vec<u8>) -> Vec<u8> {
    m1::RelayFrame { frame: Some(m1::relay_frame::Frame::Control(control)) }.encode_to_vec()
}

/// A `RelayFrame` holding a relay's frame of `kind`.
fn from_relay(kind: m1::from_relay::Kind) -> Vec<u8> {
    relay_frame(m1::FromRelay { kind: Some(kind) }.encode_to_vec())
}

/// A field `field` of a message, empty: its tag, then a length of 0.
fn empty_field(field: u8) -> Vec<u8> {
    vec![field << 3 | 2, 0]
}

#[test]
fn a_kind_not_known_is_read_as_its_field_and_a_field_not_known_in_a_known_kind_is_passed_over() {
    assert_eq!(ToRelay::decode(&relay_frame(empty_field(10)), Major::One), Decoded::Unknown { kind: 10 });
    assert_eq!(FromRelay::decode(&relay_frame(empty_field(14)), Major::One), Decoded::Unknown { kind: 14 });
    assert_eq!(ToRelay::decode(&relay_frame(Vec::new()), Major::One), Decoded::Unknown { kind: 0 }, "no kind at all");
    // A ping (field 7) with a field 3 of its own that this release doesn't know.
    let ping = [7 << 3 | 2, 2, 3 << 3, 1].to_vec();
    assert_eq!(ToRelay::decode(&relay_frame(ping), Major::One), Decoded::Frame(Wire::Control(ToRelay::Ping)));
}

#[test]
fn a_reason_this_release_doesnt_know_is_read_as_unknown() {
    let refused = from_relay(m1::from_relay::Kind::Refused(m1::Refused { why: 99 }));
    assert_eq!(
        FromRelay::decode(&refused, Major::One),
        Decoded::Frame(Wire::Control(FromRelay::Refused(Refused::Unknown)))
    );
    let not_listening = from_relay(m1::from_relay::Kind::NotListening(m1::NotListening { why: 0 }));
    let unknown = FromRelay::NotListening(ListenRefused::Unknown);
    assert_eq!(FromRelay::decode(&not_listening, Major::One), Decoded::Frame(Wire::Control(unknown)));
    let not_dialed = from_relay(m1::from_relay::Kind::NotDialed(m1::NotDialed { ask: 3, why: 42 }));
    let unknown = FromRelay::NotDialed { ask: 3, why: DialRefused::Unknown };
    assert_eq!(FromRelay::decode(&not_dialed, Major::One), Decoded::Frame(Wire::Control(unknown)));
}

#[test]
fn a_known_kind_missing_what_it_needs_or_out_of_range_and_a_frame_of_neither_field_are_no_frame() {
    use m1::from_relay::Kind;
    let address = |ip: Vec<u8>, port| Some(m1::Address { ip, port });
    let proved = |address, keeps_place| Kind::Proved(m1::Proved { address, secret: vec![1; 32], keeps_place });
    let unreadable = [
        proved(None, 1),
        proved(address(vec![1; 5], 1), 1),
        proved(address(vec![1; 4], 65_536), 1),
        proved(address(vec![1; 4], 1), 65_536),
        Kind::Challenge(m1::Challenge { nonce: vec![1; 31], capabilities: Vec::new() }),
        Kind::Place(m1::Place { listening: true, dials: vec![m1::PlaceDial { dial: None }], more: false }),
    ];
    for kind in unreadable {
        let bytes = from_relay(kind.clone());
        assert_eq!(FromRelay::decode(&bytes, Major::One), Decoded::Unreadable, "{kind:?}");
    }
    let dial = m1::ToRelay { kind: Some(m1::to_relay::Kind::Dial(m1::Dial { ask: 1, to: vec![1; 33] })) };
    assert_eq!(ToRelay::decode(&relay_frame(dial.encode_to_vec()), Major::One), Decoded::Unreadable);
    assert_eq!(ToRelay::decode(&[], Major::One), Decoded::Unreadable, "neither a control frame nor a packet");
    assert_eq!(ToRelay::decode(&[0xff, 0xff], Major::One), Decoded::Unreadable, "no message at all");
}

#[test]
fn capabilities_past_their_bounds_are_read_as_they_came_for_the_other_end_to_refuse() {
    let past = vec!["x".repeat(LONGEST + 1)];
    let challenge =
        from_relay(m1::from_relay::Kind::Challenge(m1::Challenge { nonce: vec![1; 32], capabilities: past }));
    let Decoded::Frame(Wire::Control(FromRelay::Challenge { capabilities, .. })) =
        FromRelay::decode(&challenge, Major::One)
    else {
        panic!("not read")
    };
    assert!(!capabilities.within_bounds());
}
