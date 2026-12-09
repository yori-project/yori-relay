//! Legacy held to 0.1.0's bytes, `golden/0.1.0/`, captured from 0.1.0's
//! own code: the frozen types write and read exactly those, and so does a
//! live link in legacy. Nothing here writes them.

use super::frames;
use super::own::{Legacy, VERSION};
use crate::capabilities::Capabilities;
use crate::frame::{
    self, Coded, Decoded, DialRefused, FromRelay, ListenRefused, Refused, ToRelay, Wire, datagram, from_datagram,
};
use crate::golden::GoldenFolder;
use crate::link::Received;
use crate::link::written::{read, written};
use crate::major::Major;
use crate::samples::{self, MACHINE_PACKET, RELAY_PACKET, packet};
use bytes::Bytes;
use serde::Serialize;
use serde::de::DeserializeOwned;

/// The refusal 0.1.0 says when a proof's version isn't its own, which this
/// release never says: it reads it as a reason it doesn't know.
const REFUSED_VERSION: &str = "from_relay/Refused-Version.bin";

fn golden() -> GoldenFolder {
    GoldenFolder::of("0.1.0")
}

/// A golden frame's body: what follows its length.
fn body(name: &str) -> Vec<u8> {
    let whole = golden().read(name);
    let (length, body) = whole.split_at(4);
    assert_eq!(u32::from_be_bytes(length.try_into().unwrap()) as usize, body.len(), "{name}");
    body.to_vec()
}

/// The frozen types write `frame` as `name` holds it, and read it back.
fn frozen_holds<F>(name: &str, frame: F)
where
    F: Legacy + Clone + PartialEq + std::fmt::Debug,
    F::Frozen: Serialize + DeserializeOwned,
{
    let frozen = frames::Wire::Control(frame.clone().frozen().expect("legacy has words for it"));
    assert_eq!(postcard::to_stdvec(&frozen).unwrap(), body(name), "{name}");
    let read: frames::Wire<F::Frozen> = postcard::from_bytes(&body(name)).unwrap();
    let frames::Wire::Control(read) = read else { panic!("{name} read as a packet") };
    assert_eq!(F::own(read), frame, "{name}");
}

#[test]
fn the_frozen_types_write_and_read_every_frame_of_0_1_0() {
    for (name, frame) in samples::to_relay(&Capabilities::default()) {
        frozen_holds(&format!("to_relay/{name}.bin"), frame);
    }
    for (name, frame) in samples::from_relay(&Capabilities::default()) {
        frozen_holds(&format!("from_relay/{name}.bin"), frame);
    }
    let version = frames::Wire::Control(frames::FromRelay::Refused(frames::Refused::Version { relay: u16::MAX }));
    assert_eq!(postcard::to_stdvec(&version).unwrap(), body(REFUSED_VERSION));
    for (name, dial) in [("to_relay/Packet.bin", MACHINE_PACKET), ("from_relay/Packet.bin", RELAY_PACKET)] {
        let frozen = frames::Wire::<frames::ToRelay>::Packet { dial: frames::DialId(dial.0), packet: packet().into() };
        assert_eq!(postcard::to_stdvec(&frozen).unwrap(), body(name), "{name}");
    }
}

#[tokio::test]
async fn a_live_link_in_legacy_writes_and_reads_every_frame_of_0_1_0() {
    for (name, frame) in samples::to_relay(&Capabilities::default()) {
        let name = format!("to_relay/{name}.bin");
        let bytes = written(Major::Legacy, |sender| sender.control(frame.clone())).await;
        assert_eq!(bytes, golden().read(&name), "{name}");
        assert_eq!(read::<ToRelay>(Major::Legacy, bytes).await, Received::Control(frame), "{name}");
    }
    for (name, frame) in samples::from_relay(&Capabilities::default()) {
        let name = format!("from_relay/{name}.bin");
        let bytes = written(Major::Legacy, |sender| sender.control(frame.clone())).await;
        assert_eq!(bytes, golden().read(&name), "{name}");
        assert_eq!(read::<FromRelay>(Major::Legacy, bytes).await, Received::Control(frame), "{name}");
    }
    let version = read::<FromRelay>(Major::Legacy, golden().read(REFUSED_VERSION)).await;
    assert_eq!(version, Received::Control(FromRelay::Refused(Refused::Unknown)));
}

#[tokio::test]
async fn a_live_link_in_legacy_writes_and_reads_packets_and_datagrams_as_0_1_0() {
    let to = written::<ToRelay>(Major::Legacy, |sender| assert!(sender.packet(MACHINE_PACKET, &packet()))).await;
    assert_eq!(to, golden().read("to_relay/Packet.bin"));
    let from = written::<FromRelay>(Major::Legacy, |sender| assert!(sender.packet(RELAY_PACKET, &packet()))).await;
    assert_eq!(from, golden().read("from_relay/Packet.bin"));
    let to_read = Received::Packet(MACHINE_PACKET, Bytes::from(packet()), crate::link::Carried::Stream);
    assert_eq!(read::<ToRelay>(Major::Legacy, to).await, to_read);
    let from_read = Received::Packet(RELAY_PACKET, Bytes::from(packet()), crate::link::Carried::Stream);
    assert_eq!(read::<FromRelay>(Major::Legacy, from).await, from_read);
    for (name, dial) in [("datagram/to_relay.bin", MACHINE_PACKET), ("datagram/from_relay.bin", RELAY_PACKET)] {
        assert_eq!(datagram(dial, &packet()), golden().read(name), "{name}");
        assert_eq!(from_datagram(&Bytes::from(golden().read(name))), Some((dial, Bytes::from(packet()))));
    }
}

#[test]
fn every_golden_frame_of_0_1_0_is_one_held_here() {
    let named = |frames: Vec<&str>, sub: &str| {
        let mut names: Vec<String> = frames.into_iter().map(|name| format!("{sub}/{name}.bin")).collect();
        names.push(format!("{sub}/Packet.bin"));
        names.sort();
        names
    };
    assert_eq!(
        golden().names("to_relay"),
        named(samples::to_relay(&Capabilities::default()).into_iter().map(|(name, _)| name).collect(), "to_relay")
    );
    let mut from_relay =
        named(samples::from_relay(&Capabilities::default()).into_iter().map(|(name, _)| name).collect(), "from_relay");
    from_relay.push(REFUSED_VERSION.to_string());
    from_relay.sort();
    assert_eq!(golden().names("from_relay"), from_relay);
}

#[test]
fn legacy_says_version_2_as_0_1_0_does_and_reads_none_of_what_comes_with_a_proof() {
    assert_eq!(VERSION, 2);
    let listing = Capabilities::new(["a-capability"]).unwrap();
    let (_, prove) = samples::to_relay(&listing).remove(0);
    let encoded = ToRelay::encode(Wire::Control(prove), Major::Legacy).unwrap();
    assert_eq!(encoded, body("to_relay/Prove-Name.bin"), "a capability is left out");
}

#[test]
fn a_reason_this_release_doesnt_know_is_never_said_in_legacy() {
    let unsayable = [
        FromRelay::Refused(Refused::Unknown),
        FromRelay::NotListening(ListenRefused::Unknown),
        FromRelay::NotDialed { ask: 1, why: DialRefused::Unknown },
    ];
    for frame in unsayable {
        assert_eq!(FromRelay::encode(Wire::Control(frame.clone()), Major::Legacy), None, "{frame:?}");
    }
}

#[test]
fn a_kind_past_the_last_is_unknown_and_a_known_kind_that_cant_be_read_is_no_frame() {
    assert_eq!(ToRelay::decode(&[0, 9, 0xff, 0xff, 0xff], Major::Legacy), Decoded::Unknown { kind: 9 });
    assert_eq!(FromRelay::decode(&[0, 13], Major::Legacy), Decoded::Unknown { kind: 13 });
    // A dial with no fields, a `Wire` variant past a packet's, and a ping
    // with a byte after it.
    for bytes in [&[0, 2][..], &[2, 9, 1], &[0, 6, 0]] {
        assert_eq!(ToRelay::decode(bytes, Major::Legacy), Decoded::Unreadable, "{bytes:?}");
    }
}

#[test]
fn a_place_is_said_in_legacy_as_0_1_0_says_it() {
    let dial = frame::PlaceDial::Asked { ask: 1, dial: frame::DialId(2), open: true };
    let dials = vec![dial; frame::PLACE_DIALS + 1];
    let said = frame::place_said(true, &dials, Major::Legacy);
    let counts: Vec<(usize, bool)> = said
        .iter()
        .map(|frame| match frame {
            FromRelay::Place { dials, more, .. } => (dials.len(), *more),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(counts, [(frame::PLACE_DIALS, true), (1, false)]);
    assert_eq!(frame::place_said(false, &[], Major::Legacy).len(), 1, "none, in one frame");
}
