use super::*;
use crate::frame::{FromRelay, ToRelay};
use crate::major::Major;
use futures_util::SinkExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio_util::codec::FramedWrite;

/// Two ends of one in-memory stream.
fn pair() -> (Link<ToRelay, FromRelay>, Link<FromRelay, ToRelay>) {
    let (machine, relay) = tokio::io::duplex(4 * MAX_FRAME);
    let (machine_read, machine_write) = tokio::io::split(machine);
    let (relay_read, relay_write) = tokio::io::split(relay);
    (over(machine_read, machine_write, None, Major::Legacy), over(relay_read, relay_write, None, Major::Legacy))
}

#[tokio::test]
async fn a_control_frame_said_after_packets_is_read_after_them() {
    let (machine, mut relay) = pair();
    for n in 1..=3u8 {
        assert!(machine.sender.packet_on_stream(DialId(1), &[n]));
    }
    // Said plainly it would go ahead of the packets still waiting.
    machine.sender.control_after_packets(ToRelay::Leaving);
    for n in 1..=3u8 {
        let packet = Bytes::from(vec![n]);
        assert_eq!(relay.receiver.next().await, Ok(Received::Packet(DialId(1), packet, Carried::Stream)));
    }
    assert_eq!(relay.receiver.next().await, Ok(Received::Control(ToRelay::Leaving)));
}

#[tokio::test]
async fn control_frames_are_read_in_the_order_said_whether_or_not_in_turn() {
    let (machine, mut relay) = pair();
    assert!(machine.sender.packet_on_stream(DialId(1), &[1]));
    machine.sender.control_after_packets(ToRelay::Leaving);
    machine.sender.control(ToRelay::Ping);
    assert_eq!(relay.receiver.next().await, Ok(Received::Packet(DialId(1), Bytes::from_static(&[1]), Carried::Stream)));
    assert_eq!(relay.receiver.next().await, Ok(Received::Control(ToRelay::Leaving)));
    assert_eq!(relay.receiver.next().await, Ok(Received::Control(ToRelay::Ping)));
}

#[tokio::test]
async fn a_stream_carries_control_frames_and_packets_in_order() {
    let (machine, mut relay) = pair();
    machine.sender.control(ToRelay::Listen);
    assert!(machine.sender.packet(DialId(3), &[7; MAX_PACKET]));
    assert_eq!(relay.receiver.next().await, Ok(Received::Control(ToRelay::Listen)));
    let packet = Bytes::from(vec![7; MAX_PACKET]);
    assert_eq!(relay.receiver.next().await, Ok(Received::Packet(DialId(3), packet, Carried::Stream)));
}

#[tokio::test]
async fn a_packet_that_is_empty_or_too_big_is_never_sent() {
    let (machine, mut relay) = pair();
    assert!(!machine.sender.packet(DialId(1), &[]));
    assert!(!machine.sender.packet(DialId(1), &[0; MAX_PACKET + 1]));
    machine.sender.control(ToRelay::Ping);
    assert_eq!(relay.receiver.next().await, Ok(Received::Control(ToRelay::Ping)));
}

#[tokio::test]
async fn bytes_that_are_no_frame_end_the_connection_as_unreadable() {
    let (machine, relay) = tokio::io::duplex(4 * MAX_FRAME);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::Legacy);
    let mut raw = FramedWrite::new(machine, codec());
    // A frame with a byte after it, then (never read) a good one.
    let mut frame = ToRelay::encode(Wire::Control(ToRelay::Ping), Major::Legacy).unwrap();
    frame.push(0);
    raw.send(Bytes::from(frame)).await.unwrap();
    assert_eq!(relay.receiver.next().await, Err(WhyOver::Unreadable));
}

#[tokio::test]
async fn a_length_past_any_frames_ends_the_connection_as_unreadable() {
    let (mut machine, relay) = tokio::io::duplex(4 * MAX_FRAME);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::Legacy);
    let too_long = u32::try_from(MAX_FRAME + 1).unwrap();
    machine.write_all(&too_long.to_be_bytes()).await.unwrap();
    assert_eq!(relay.receiver.next().await, Err(WhyOver::Unreadable));
}

#[tokio::test]
async fn a_stream_that_ends_ends_the_connection_as_closed() {
    let (machine, relay) = tokio::io::duplex(4 * MAX_FRAME);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::Legacy);
    drop(machine);
    assert_eq!(relay.receiver.next().await, Err(WhyOver::Closed));
}

#[tokio::test]
async fn a_packet_frame_that_is_empty_or_too_big_is_passed_over() {
    let (machine, relay) = tokio::io::duplex(8 * MAX_FRAME);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::Legacy);
    let mut raw = FramedWrite::new(machine, codec());
    for size in [MAX_PACKET + 1, 0, MAX_PACKET] {
        let frame = Wire::<ToRelay>::Packet { dial: DialId(size as u32), packet: Bytes::from(vec![1; size]) };
        raw.send(Bytes::from(ToRelay::encode(frame, Major::Legacy).unwrap())).await.unwrap();
    }
    let whole = Bytes::from(vec![1; MAX_PACKET]);
    assert_eq!(relay.receiver.next().await, Ok(Received::Packet(DialId(MAX_PACKET as u32), whole, Carried::Stream)));
}

#[tokio::test]
async fn an_end_that_reads_no_control_frames_is_hung_up_on_and_none_is_dropped() {
    // The machine's end is never read, and holds a frame or two.
    let (_machine, relay) = tokio::io::duplex(16);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::Legacy);
    let waiting = tokio::time::timeout(Duration::from_millis(50), relay.receiver.next()).await;
    assert!(waiting.is_err(), "a quiet connection carries on");
    // More than the queue takes: the first too many ends it.
    for dial in 0..2 * CONTROL_QUEUE as u32 {
        relay.sender.control(FromRelay::Ended { dial: DialId(dial) });
    }
    assert_eq!(relay.receiver.next().await, Err(WhyOver::NotReading));
}

#[tokio::test]
async fn frames_said_all_at_once_wait_their_turn_and_all_arrive() {
    let (mut machine, relay) = pair();
    let many = 4 * CONTROL_QUEUE as u32;
    let saying = relay.sender.control_all((0..many).map(|dial| FromRelay::Ended { dial: DialId(dial) }));
    let reading = async {
        for dial in 0..many {
            assert_eq!(machine.receiver.next().await, Ok(Received::Control(FromRelay::Ended { dial: DialId(dial) })));
        }
    };
    let both = async { tokio::join!(saying, reading) };
    tokio::time::timeout(Duration::from_secs(10), both).await.expect("not all of them arrived");
}

#[tokio::test(start_paused = true)]
async fn a_control_frame_said_while_frames_are_said_all_at_once_goes_too_and_the_connection_stays() {
    // The machine's end reads nothing yet, so what is said all at once
    // waits in the queue.
    let (machine, relay) = tokio::io::duplex(16);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::Legacy);
    let many = 4 * CONTROL_QUEUE as u32;
    let sender = relay.sender.clone();
    let saying = tokio::spawn(async move {
        sender.control_all((0..many).map(|dial| FromRelay::Ended { dial: DialId(dial) })).await;
    });
    // On a paused clock this wakes only once every task waits: the
    // burst has queued all it will before the machine reads.
    tokio::time::sleep(Duration::from_millis(1)).await;
    relay.sender.control(FromRelay::Limiting);
    let (machine_read, machine_write) = tokio::io::split(machine);
    let mut machine: Link<ToRelay, FromRelay> = over(machine_read, machine_write, None, Major::Legacy);
    let reading = async {
        let mut heard = 0;
        while heard < many + 1 {
            match machine.receiver.next().await {
                Ok(Received::Control(_)) => heard += 1,
                other => panic!("after {heard}: {other:?}"),
            }
        }
    };
    tokio::select! {
        () = reading => {}
        ended = relay.receiver.next() => panic!("the connection ended: {ended:?}"),
    }
    saying.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_end_that_takes_none_of_what_is_said_all_at_once_for_its_silence_is_hung_up_on() {
    let (_machine, relay) = tokio::io::duplex(16);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::Legacy);
    let started = tokio::time::Instant::now();
    relay.sender.control_all((0..2 * CONTROL_QUEUE as u32).map(|dial| FromRelay::Ended { dial: DialId(dial) })).await;
    assert!(started.elapsed() >= frame::SILENT_FOR, "gave up after {:?}", started.elapsed());
    assert_eq!(relay.receiver.next().await, Err(WhyOver::NotReading));
}

#[tokio::test]
async fn closing_writes_what_was_queued_first() {
    let (mut machine, relay) = pair();
    relay.sender.control(FromRelay::Listening);
    drop(relay.sender);
    relay.receiver.close().await;
    assert_eq!(machine.receiver.next().await, Ok(Received::Control(FromRelay::Listening)));
    assert_eq!(machine.receiver.next().await, Err(WhyOver::Closed));
}

/// A link reading what `raw` writes, frame by frame, to a relay's end.
fn written_by_hand() -> (FramedWrite<tokio::io::DuplexStream, LengthDelimitedCodec>, Link<FromRelay, ToRelay>) {
    let (machine, relay) = tokio::io::duplex(4 * MAX_FRAME);
    let (read, write) = tokio::io::split(relay);
    (FramedWrite::new(machine, codec()), over(read, write, None, Major::Legacy))
}

#[tokio::test]
async fn a_control_frame_of_a_kind_past_the_last_is_read_as_unknown_and_the_connection_goes_on() {
    let (mut raw, mut relay) = written_by_hand();
    // Kind 9, one past a machine's last, with fields nothing here reads.
    raw.send(Bytes::from_static(&[0, 9, 0xff, 0xff, 0xff])).await.unwrap();
    raw.send(Bytes::from(ToRelay::encode(Wire::Control(ToRelay::Ping), Major::Legacy).unwrap())).await.unwrap();
    assert_eq!(relay.receiver.next().await, Ok(Received::Unknown { kind: 9, length: 5 }));
    assert_eq!(relay.receiver.next().await, Ok(Received::Control(ToRelay::Ping)));
}

#[tokio::test]
async fn a_known_kind_that_cant_be_read_an_unknown_wire_variant_and_garbage_are_unreadable() {
    // A dial with no fields, a `Wire` variant past a packet's, and bytes
    // that are no numbers at all.
    let unreadable: [&'static [u8]; 3] = [&[0, 2], &[2, 9, 1], &[0xff, 0xff, 0xff, 0xff, 0xff, 0xff]];
    for bytes in unreadable {
        let (mut raw, mut relay) = written_by_hand();
        raw.send(Bytes::from_static(bytes)).await.unwrap();
        assert_eq!(relay.receiver.next().await, Err(WhyOver::Unreadable), "{bytes:?}");
    }
}

#[tokio::test]
async fn a_frame_of_an_unknown_kind_is_held_behind_a_packet_that_came_before_it() {
    let (relay, machine) = quic_pair().await;
    let (mut send, _receive) = relay.open_bi().await.unwrap();
    // The stream opened, with a ping on it, then a packet in a datagram.
    send.write_all(&[0, 0, 0, 2, 0, 6]).await.unwrap();
    relay.send_datagram(frame::datagram(DialId(3), b"first")).unwrap();
    let (machine_send, machine_receive) = machine.accept_bi().await.unwrap();
    while machine.stats().frame_rx.datagram == 0 {
        tokio::task::yield_now().await;
    }
    let mut link: Link<ToRelay, FromRelay> = over(machine_receive, machine_send, Some(machine.clone()), Major::Legacy);
    // A frame of kind 13, one past a relay's last, read from the stream
    // once the packet had come: the packet first, the frame held.
    let unknown = Received::Unknown { kind: 13, length: 3 };
    let first = link.receiver.packet_before(unknown);
    assert_eq!(first, Received::Packet(DialId(3), Bytes::from_static(b"first"), Carried::Datagram));
    assert_eq!(link.receiver.next().await, Ok(Received::Unknown { kind: 13, length: 3 }));
}

/// A relay's QUIC connection and a machine's, on loopback, the machine
/// knowing the relay by its pin.
async fn quic_pair() -> (quinn::Connection, quinn::Connection) {
    let key = rcgen::KeyPair::generate().unwrap();
    let certificate =
        rcgen::CertificateParams::new(vec!["relay.invalid".to_string()]).unwrap().self_signed(&key).unwrap();
    let pin = crate::pin::of(certificate.der()).unwrap();
    let private = rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.der().clone()], private)
        .unwrap();
    tls.alpn_protocols = crate::major::quic_names(&crate::major::SPOKEN);
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls).unwrap();
    let mut server = quinn::ServerConfig::with_crypto(Arc::new(crypto));
    server.transport_config(Arc::new(crate::transport::transport(true).unwrap()));
    let relay = quinn::Endpoint::server(server, "127.0.0.1:0".parse().unwrap()).unwrap();
    let machine = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
    let names = crate::major::quic_names(&[Major::Legacy]);
    let tls = crate::handshake::check::tls(&crate::handshake::check::Check::Pinned(pin), names).unwrap();
    let connecting = crate::handshake::quic::connect(&machine, relay.local_addr().unwrap(), "relay.invalid", tls);
    let (machine, relay) = tokio::join!(connecting, async { relay.accept().await.unwrap().await.unwrap() });
    (relay, machine.unwrap_or_else(|_| panic!("no QUIC connection to the relay")))
}

#[tokio::test]
async fn in_major_one_a_control_frame_of_a_kind_not_known_is_read_as_its_field_and_the_connection_goes_on() {
    let (machine, relay) = tokio::io::duplex(4 * MAX_FRAME);
    let (read, write) = tokio::io::split(relay);
    let mut relay: Link<FromRelay, ToRelay> = over(read, write, None, Major::One);
    let mut raw = FramedWrite::new(machine, codec());
    // A `RelayFrame` whose control frame is a `ToRelay` of field 10, one
    // past a machine's last, then a ping.
    raw.send(Bytes::from_static(&[0x0a, 0x02, 0x52, 0x00])).await.unwrap();
    raw.send(Bytes::from(ToRelay::encode(Wire::Control(ToRelay::Ping), Major::One).unwrap())).await.unwrap();
    assert_eq!(relay.receiver.next().await, Ok(Received::Unknown { kind: 10, length: 4 }));
    assert_eq!(relay.receiver.next().await, Ok(Received::Control(ToRelay::Ping)));
    // A frame that is neither a control frame nor a packet.
    raw.send(Bytes::from_static(&[])).await.unwrap();
    assert_eq!(relay.receiver.next().await, Err(WhyOver::Unreadable));
}
