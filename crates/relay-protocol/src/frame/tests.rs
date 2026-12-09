use super::*;
use crate::major::{Major, SPOKEN};
use proptest::prelude::*;

/// What `bytes` read as in `major`, as `F`: when a frame, written again
/// and read back the same (a frame legacy has no words for is never
/// written).
fn reads_back<F: Coded + Clone + PartialEq + std::fmt::Debug>(bytes: &[u8], major: Major) -> Result<(), TestCaseError> {
    if let Decoded::Frame(frame) = F::decode(bytes, major)
        && let Some(again) = F::encode(frame.clone(), major)
    {
        prop_assert_eq!(F::decode(&again, major), Decoded::Frame(frame));
    }
    Ok(())
}

#[test]
fn a_machine_takes_a_relay_to_keep_its_place_for_what_it_says_within_bounds() {
    assert_eq!(kept_for(90), Duration::from_secs(90));
    assert_eq!(kept_for(30), KEEPS_PLACE_LEAST);
    assert_eq!(kept_for(600), KEEPS_PLACE_MOST);
    assert_eq!(kept_for(0), KEEPS_PLACE_LEAST, "a relay can't make it give its place up at once");
    assert_eq!(kept_for(u16::MAX), KEEPS_PLACE_MOST, "a relay can't make it wait for ever");
}

#[test]
fn a_datagram_is_the_dial_then_the_packet() {
    let sent = datagram(DialId(0x0102_0304), b"quic");
    assert_eq!(&sent[..], b"\x01\x02\x03\x04quic");
    assert_eq!(from_datagram(&sent), Some((DialId(0x0102_0304), Bytes::from_static(b"quic"))));
    // No packet, no dial, or more than a packet.
    assert_eq!(from_datagram(&Bytes::from_static(b"\x01\x02\x03\x04")), None);
    assert_eq!(from_datagram(&Bytes::from_static(b"\x01\x02")), None);
    assert_eq!(from_datagram(&datagram(DialId(1), &[0; MAX_PACKET + 1])), None);
    assert!(from_datagram(&datagram(DialId(1), &[0; MAX_PACKET])).is_some());
}

proptest! {
    /// Whatever arrives, reading it as a frame in either major never
    /// panics, and what reads as one writes back as the same frame.
    #[test]
    fn arbitrary_frames_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..MAX_FRAME + 8)) {
        for major in SPOKEN {
            reads_back::<ToRelay>(&bytes, major)?;
            reads_back::<FromRelay>(&bytes, major)?;
        }
    }

    /// Whatever arrives, reading it as a datagram never panics, and what
    /// reads as one writes back as the same bytes.
    #[test]
    fn arbitrary_datagrams_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..MAX_FRAME + 8)) {
        let bytes = Bytes::from(bytes);
        if let Some((dial, packet)) = from_datagram(&bytes) {
            prop_assert_eq!(datagram(dial, &packet), bytes);
        }
    }
}
