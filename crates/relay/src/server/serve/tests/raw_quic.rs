//! A connection to a relay over QUIC by hand, below the frames: what is
//! written to its stream goes as it is, so a test may send what no
//! machine's link writes (bytes that are no frame, or a frame of a kind
//! the relay doesn't know), in the major it offers alone.

use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::WAIT;
use std::sync::Arc;
use yori_relay_protocol::capabilities::Capabilities;
use yori_relay_protocol::frame::{Coded as _, Decoded, FromRelay, ToRelay, Wire};
use yori_relay_protocol::handshake::check::Check;
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::major::{Major, quic_names};
use yori_relay_protocol::proof::Exported;
use yori_relay_protocol::proof::{self, Challenged, EXPORT_LABEL, EXPORTED};

pub(super) struct RawQuic {
    send: quinn::SendStream,
    receive: quinn::RecvStream,
    connection: quinn::Connection,
    /// The relay's challenge.
    nonce: [u8; 32],
    major: Major,
}

impl RawQuic {
    /// A connection that proved `key`, its frames written by hand in the
    /// newest major.
    pub(super) async fn proved(relay: &TestRelay, key: &TestSigner) -> RawQuic {
        RawQuic::proved_in(relay, key, Major::One).await
    }

    /// [`RawQuic::proved`], in `major`.
    pub(super) async fn proved_in(relay: &TestRelay, key: &TestSigner, major: Major) -> RawQuic {
        let transport = yori_relay_protocol::transport::transport(false).unwrap();
        RawQuic::proved_over(relay, key, transport, major).await
    }

    /// [`RawQuic::proved`], over `transport`, in `major`.
    pub(super) async fn proved_over(
        relay: &TestRelay,
        key: &TestSigner,
        transport: quinn::TransportConfig,
        major: Major,
    ) -> RawQuic {
        let mut raw = RawQuic::unproved_over(relay, transport, major).await;
        let prove = raw.proof(relay, key);
        raw.says(prove).await;
        let answer = raw.heard().await;
        assert!(matches!(answer, Some(Wire::Control(FromRelay::Proved { .. }))), "{answer:?}");
        raw
    }

    /// A connection in `major` that read the relay's challenge, and has
    /// said nothing.
    pub(super) async fn unproved(relay: &TestRelay, major: Major) -> RawQuic {
        RawQuic::unproved_over(relay, yori_relay_protocol::transport::transport(false).unwrap(), major).await
    }

    async fn unproved_over(relay: &TestRelay, transport: quinn::TransportConfig, major: Major) -> RawQuic {
        let check = Check::Pinned(relay.relay.pin());
        let tls = yori_relay_protocol::handshake::check::tls(&check, quic_names(&[major])).unwrap();
        let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap();
        let mut config = quinn::ClientConfig::new(Arc::new(crypto));
        config.transport_config(Arc::new(transport));
        let endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
        let connection = endpoint.connect_with(config, relay.relay.udp_addr(), "relay.invalid").unwrap().await.unwrap();
        let (send, receive) = connection.accept_bi().await.unwrap();
        let mut raw = RawQuic { send, receive, connection, nonce: [0; 32], major };
        let Some(Wire::Control(FromRelay::Challenge { nonce, .. })) = raw.heard().await else { panic!("no challenge") };
        raw.nonce = nonce;
        raw
    }

    /// `key`'s proof on this connection, to `relay`.
    pub(super) fn proof(&self, relay: &TestRelay, key: &TestSigner) -> ToRelay {
        let mut exported = [0u8; EXPORTED];
        self.connection.export_keying_material(&mut exported, EXPORT_LABEL, b"").unwrap();
        let (exported, known) = (Exported::new(exported), relay.at_over_udp().known_as());
        let signature = proof::sign(key, &Challenged { nonce: &self.nonce, relay: &known, exported: &exported });
        let (key, capabilities) = (*key.key().as_bytes(), Capabilities::default());
        ToRelay::Prove { key, relay: known, signature, takes_over: None, capabilities }
    }

    /// Write `frame` in the connection's major, after its length.
    pub(super) async fn says(&mut self, frame: ToRelay) {
        self.says_bytes(&ToRelay::encode(Wire::Control(frame), self.major).unwrap()).await;
    }

    /// Write `proof`, a `Prove` in major 1, listing `capabilities` as they
    /// are, past their bounds too (which no machine's link writes): a
    /// `ToRelay` whose proof field is said twice, the second holding only
    /// the capabilities, is read as one proof holding both.
    pub(super) async fn says_proof_listing(&mut self, proof: ToRelay, capabilities: &[String]) {
        assert_eq!(self.major, Major::One);
        let Some(said) = ToRelay::encode(Wire::Control(proof), Major::One) else { unreachable!() };
        // The `RelayFrame` holds its control frame after a tag and a length.
        let control = &said[1 + varint(said.len() - 1).len()..];
        let listed: Vec<u8> = capabilities.iter().flat_map(|name| field(5, name.as_bytes())).collect();
        let control = [control, &field(1, &listed)].concat();
        self.says_bytes(&field(1, &control)).await;
    }

    /// Write `frame`, whatever it is, after its length.
    pub(super) async fn says_bytes(&mut self, frame: &[u8]) {
        self.send.write_all(&u32::try_from(frame.len()).unwrap().to_be_bytes()).await.unwrap();
        self.send.write_all(frame).await.unwrap();
    }

    /// Write bytes as they are, with no length.
    pub(super) async fn writes(&mut self, bytes: &[u8]) {
        self.send.write_all(bytes).await.unwrap();
    }

    /// The next frame the relay says, in the connection's major: its
    /// length, then it. `None` once the relay hung up.
    pub(super) async fn heard(&mut self) -> Option<Wire<FromRelay>> {
        let read = async {
            let mut length = [0u8; 4];
            self.receive.read_exact(&mut length).await.ok()?;
            let mut frame = vec![0u8; u32::from_be_bytes(length) as usize];
            self.receive.read_exact(&mut frame).await.ok()?;
            match FromRelay::decode(&frame, self.major) {
                Decoded::Frame(frame) => Some(frame),
                other => panic!("the relay said {other:?}"),
            }
        };
        tokio::time::timeout(WAIT, read).await.expect("the relay said nothing")
    }
}

/// A field of Protocol Buffers holding `bytes`: its tag, numbered
/// `number` with bytes after it, their length, and them.
fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
    [&[number << 3 | 2][..], &varint(bytes.len()), bytes].concat()
}

/// `n` as Protocol Buffers writes a length.
fn varint(mut n: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    while n >= 0x80 {
        bytes.push(u8::try_from(n & 0x7f).unwrap() | 0x80);
        n >>= 7;
    }
    bytes.push(u8::try_from(n).unwrap());
    bytes
}
