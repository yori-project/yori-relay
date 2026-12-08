//! A connection to a relay over QUIC by hand, below the frames: what is
//! written to its stream goes as it is, so a test may send what no
//! machine's link writes (bytes that are no frame, or a frame of a kind
//! the relay doesn't know).

use crate::by_hand::signer::TestSigner;
use crate::by_hand::test_relay::TestRelay;
use crate::by_hand::waiting::WAIT;
use std::sync::Arc;
use yori_relay_protocol::frame::{ALPN, FromRelay, ToRelay, VERSION, Wire};
use yori_relay_protocol::handshake::check::Check;
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::proof::Exported;
use yori_relay_protocol::proof::{self, Challenged, EXPORT_LABEL, EXPORTED};

pub(super) struct RawQuic {
    send: quinn::SendStream,
    receive: quinn::RecvStream,
    connection: quinn::Connection,
    /// The relay's challenge.
    nonce: [u8; 32],
}

impl RawQuic {
    /// A connection that proved `key`, its frames written by hand.
    pub(super) async fn proved(relay: &TestRelay, key: &TestSigner) -> RawQuic {
        RawQuic::proved_over(relay, key, yori_relay_protocol::transport::transport(false).unwrap()).await
    }

    /// [`RawQuic::proved`], over `transport`.
    pub(super) async fn proved_over(relay: &TestRelay, key: &TestSigner, transport: quinn::TransportConfig) -> RawQuic {
        let mut raw = RawQuic::unproved_over(relay, transport).await;
        let prove = raw.proof(relay, key);
        raw.says(prove).await;
        let answer = raw.heard().await;
        assert!(matches!(answer, Some(Wire::Control(FromRelay::Proved { .. }))), "{answer:?}");
        raw
    }

    /// A connection that read the relay's challenge, and has said nothing.
    pub(super) async fn unproved(relay: &TestRelay) -> RawQuic {
        RawQuic::unproved_over(relay, yori_relay_protocol::transport::transport(false).unwrap()).await
    }

    async fn unproved_over(relay: &TestRelay, transport: quinn::TransportConfig) -> RawQuic {
        let tls = yori_relay_protocol::handshake::check::tls(&Check::Pinned(relay.relay.pin()), ALPN).unwrap();
        let crypto = quinn::crypto::rustls::QuicClientConfig::try_from(tls).unwrap();
        let mut config = quinn::ClientConfig::new(Arc::new(crypto));
        config.transport_config(Arc::new(transport));
        let endpoint = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
        let connection = endpoint.connect_with(config, relay.relay.udp_addr(), "relay.invalid").unwrap().await.unwrap();
        let (send, receive) = connection.accept_bi().await.unwrap();
        let mut raw = RawQuic { send, receive, connection, nonce: [0; 32] };
        let Some(Wire::Control(FromRelay::Challenge { nonce, .. })) = raw.heard().await else { panic!("no challenge") };
        raw.nonce = nonce;
        raw
    }

    /// `key`'s proof on this connection, to `relay`.
    fn proof(&self, relay: &TestRelay, key: &TestSigner) -> ToRelay {
        let mut exported = [0u8; EXPORTED];
        self.connection.export_keying_material(&mut exported, EXPORT_LABEL, b"").unwrap();
        let (exported, known) = (Exported::new(exported), relay.at_over_udp().known_as());
        let signature = proof::sign(key, &Challenged { nonce: &self.nonce, relay: &known, exported: &exported });
        ToRelay::Prove { version: VERSION, key: *key.key().as_bytes(), relay: known, signature, takes_over: None }
    }

    /// Write `frame`, after its length.
    pub(super) async fn says(&mut self, frame: ToRelay) {
        self.says_bytes(&postcard::to_stdvec(&Wire::Control(frame)).unwrap()).await;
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

    /// The next frame the relay says: its length, then it. `None` once
    /// the relay hung up.
    pub(super) async fn heard(&mut self) -> Option<Wire<FromRelay>> {
        let read = async {
            let mut length = [0u8; 4];
            self.receive.read_exact(&mut length).await.ok()?;
            let mut frame = vec![0u8; u32::from_be_bytes(length) as usize];
            self.receive.read_exact(&mut frame).await.ok()?;
            Some(postcard::from_bytes(&frame).unwrap())
        };
        tokio::time::timeout(WAIT, read).await.expect("the relay said nothing")
    }
}
