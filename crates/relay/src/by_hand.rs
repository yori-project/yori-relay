//! Tests only (the `by-hand` feature): the relay's side of the tests of
//! the relay and of a machine's end ([`test_relay`]), and a connection to
//! a relay that says only what a test tells it to ([`ByHand`]): it opens a
//! link as both ends must (`yori_relay_protocol::handshake`), then speaks
//! frame by frame, with no policy of a machine's (no retry, no racing, no
//! falling back from UDP to TCP, no following of networks).

mod asking;
pub mod certificates;
pub mod scratch;
pub mod signer;
pub mod test_relay;
pub mod waiting;

use crate::server::Relay;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use waiting::WAIT;
use yori_relay_protocol::frame::{DialId, FromRelay, PlaceDial, Refused, ToRelay};
use yori_relay_protocol::handshake::check::{self, Check};
use yori_relay_protocol::handshake::exchange::{self, Challenge, Proving, TakingOver, Untaken};
use yori_relay_protocol::handshake::{quic, tcp};
use yori_relay_protocol::key::Signer;
use yori_relay_protocol::link::{Carried, Link, Received};
use yori_relay_protocol::major::{Major, SPOKEN, quic_names};
use yori_relay_protocol::proof::{self, Challenged, Exported, KnownAs};
use yori_relay_protocol::take_over::Secret;
use yori_relay_protocol::upgrade;

/// Where a relay is for a connection by hand, and how it goes there.
#[derive(Clone)]
pub struct At {
    pub address: SocketAddr,
    /// The name its certificate is checked for, or its address.
    pub host: String,
    pub check: Check,
    pub over: Over,
    /// The majors it offers, newest first: every one this build speaks,
    /// unless a test says otherwise ([`At::offering`]).
    pub offers: Vec<Major>,
}

/// What a connection by hand goes over.
#[derive(Clone)]
pub enum Over {
    /// QUIC, from a UDP socket of its own.
    Udp,
    /// QUIC, from this endpoint, whose UDP socket it shares.
    UdpOn(quinn::Endpoint),
    /// TLS over TCP, upgraded to the relay's frames.
    Tcp,
}

impl At {
    /// `relay` over UDP, on loopback, known by its pin.
    pub fn over_udp(relay: &Relay) -> At {
        At {
            address: relay.udp_addr(),
            host: "127.0.0.1".to_string(),
            check: Check::Pinned(relay.pin()),
            over: Over::Udp,
            offers: SPOKEN.to_vec(),
        }
    }

    /// `relay` over TCP, on loopback, known by its pin.
    pub fn over_tcp(relay: &Relay) -> At {
        At { address: relay.tcp_addr(), over: Over::Tcp, ..At::over_udp(relay) }
    }

    /// The same, offering only `offers`, newest first: as a machine of
    /// an older or a newer release would.
    pub fn offering(self, offers: &[Major]) -> At {
        At { offers: offers.to_vec(), ..self }
    }

    /// How a proof names the relay here.
    pub fn known_as(&self) -> KnownAs {
        KnownAs::of(&self.check, &self.host)
    }
}

/// Why a connection by hand gave no link, as the handshake said.
pub enum Unopened {
    /// QUIC's handshake failed (a relay turning a connection away refuses
    /// it here).
    Connecting(quic::Connecting),
    /// QUIC connected, and the relay's stream never opened.
    Accepting(quic::Accepting),
    /// TCP didn't connect.
    Tcp(std::io::Error),
    /// TLS over TCP, or the upgrade, failed (a relay turning a connection
    /// away says so here).
    Opening(tcp::Opening),
    /// The relay didn't start with its challenge.
    NoChallenge,
}

/// Why a connection by hand proved no key.
pub enum NotProved {
    Unopened(Unopened),
    /// The relay refused the proof, saying why.
    Refused(Refused),
}

/// A connection that says only what a test has it say.
pub struct ByHand {
    link: Link<ToRelay, FromRelay>,
    exported: Exported,
    /// The challenge the relay sent it.
    pub challenge: Challenge,
    /// Its secret, once the relay took its proof.
    pub secret: Option<Secret>,
    /// Where the relay sees it, once the relay took its proof.
    pub address: Option<SocketAddr>,
    /// What the place it took over has, as the relay said it then.
    pub place: Vec<PlaceDial>,
    /// How many frames the relay said that place in.
    pub place_frames: usize,
    /// The relay, as the machine that opened it knows it.
    pub relay: KnownAs,
    /// How many dials it asked for: the next one's `ask`.
    asks: u32,
}

impl ByHand {
    /// A connection that has only finished its handshake, and read the
    /// relay's challenge.
    pub async fn unproved(at: &At) -> ByHand {
        match ByHand::open(at).await {
            Ok(connection) => connection,
            Err(unopened) => panic!("no connection to the relay: {}", unopened.words()),
        }
    }

    /// [`ByHand::unproved`], or why the relay, or anything on the way,
    /// gave no link.
    pub async fn open(at: &At) -> Result<ByHand, Unopened> {
        let opened = tokio::time::timeout(WAIT, link(at)).await.expect("the relay gave no answer in time");
        let (mut link, exported) = opened?;
        let challenge = tokio::time::timeout(WAIT, exchange::challenge(&mut link.receiver)).await;
        let challenge = challenge.expect("the relay sent no challenge in time").map_err(|_| Unopened::NoChallenge)?;
        let relay = at.known_as();
        let place = Vec::new();
        Ok(ByHand { link, exported, challenge, secret: None, address: None, place, place_frames: 0, relay, asks: 0 })
    }

    /// A connection that proved `key`.
    pub async fn proved(at: &At, key: &impl Signer) -> ByHand {
        match ByHand::try_proved(at, key).await {
            Ok(connection) => connection,
            Err(NotProved::Unopened(unopened)) => panic!("no connection to the relay: {}", unopened.words()),
            Err(NotProved::Refused(why)) => panic!("the proof was refused: {why:?}"),
        }
    }

    /// [`ByHand::proved`], or why there is no such connection.
    pub async fn try_proved(at: &At, key: &impl Signer) -> Result<ByHand, NotProved> {
        let mut connection = ByHand::open(at).await.map_err(NotProved::Unopened)?;
        connection.say(connection.proof(key));
        connection.proof_taken().await.map_err(NotProved::Refused)?;
        Ok(connection)
    }

    /// A connection that proved `key` and took over the place of the one
    /// whose secret is `secret`, as the take-over numbered `number`.
    pub async fn taking_over(at: &At, key: &impl Signer, secret: &Secret, number: u32) -> ByHand {
        let mut connection = ByHand::unproved(at).await;
        connection.say(connection.proof_taking_over(key, secret, number));
        connection.proof_taken().await.unwrap_or_else(|why| panic!("the take-over was refused: {why:?}"));
        connection.hears_its_place().await;
        connection
    }

    /// The relay's answer to this connection's proof. Once it took it, its
    /// secret and where the relay sees it are kept.
    async fn proof_taken(&mut self) -> Result<(), Refused> {
        let taken = tokio::time::timeout(WAIT, exchange::proof_taken(&mut self.link.receiver, 0)).await;
        match taken.expect("the relay never answered the proof") {
            Ok(taken) => {
                (self.secret, self.address) = (Some(taken.secret), Some(taken.address));
                Ok(())
            }
            Err(Untaken::Refused(why)) => Err(why),
            Err(Untaken::Broke(why)) => panic!("the relay broke the protocol: {why}"),
        }
    }

    /// The relay says what the place taken over has: it is kept.
    async fn hears_its_place(&mut self) {
        loop {
            let said = self.said().await;
            let Some(FromRelay::Place { dials, more, .. }) = said else {
                panic!("{said:?} where its place was expected")
            };
            self.place.extend(dials);
            self.place_frames += 1;
            if !more {
                return;
            }
        }
    }

    /// The proof `key` gives on this connection, as a frame a test may
    /// change before saying it.
    pub fn proof(&self, key: &impl Signer) -> ToRelay {
        self.proof_by(key, None)
    }

    /// The proof `key` gives on this connection, taking over the place of
    /// the one whose secret is `secret` as the take-over numbered `number`.
    pub fn proof_taking_over(&self, key: &impl Signer, secret: &Secret, number: u32) -> ToRelay {
        self.proof_by(key, Some(TakingOver { secret: *secret, number }))
    }

    /// The proof `key` gives on this connection, taking a place over as
    /// `takes_over` says, if it does.
    fn proof_by(&self, key: &impl Signer, takes_over: Option<TakingOver>) -> ToRelay {
        let proving = Proving { relay: &self.relay, exported: &self.exported, takes_over };
        exchange::proof(key, &self.challenge, &proving)
    }

    /// `key`'s signature over `nonce`, the relay known as `relay`, and
    /// this connection's session.
    pub fn signature(&self, key: &impl Signer, nonce: &[u8; 32], relay: &KnownAs) -> Vec<u8> {
        proof::sign(key, &Challenged { nonce, relay, exported: &self.exported })
    }

    /// Say it holds the secret it was given, and wait until the relay has
    /// heard it.
    pub async fn holds_its_secret(&mut self) {
        self.say(ToRelay::HoldsSecret);
        // Said after it, so heard after it.
        self.say(ToRelay::Ping);
        let answer = self.said().await;
        assert!(matches!(answer, Some(FromRelay::Pong { .. })), "{answer:?}");
    }

    /// The major the connection settled.
    pub fn major(&self) -> Major {
        self.link.sender.major()
    }

    pub fn say(&self, frame: ToRelay) {
        self.link.sender.control(frame);
    }

    /// Say `frame` in turn after the packets sent on the stream before
    /// it, so the relay reads them first.
    pub fn say_after_packets(&self, frame: ToRelay) {
        self.link.sender.control_after_packets(frame);
    }

    /// Send `packet` on `dial`; `false`: it was dropped before it left.
    pub fn send(&self, dial: DialId, packet: &[u8]) -> bool {
        self.link.sender.packet(dial, packet)
    }

    /// Send `packet` on `dial` on the stream; `false`: it was dropped
    /// before it left.
    pub fn send_on_stream(&self, dial: DialId, packet: &[u8]) -> bool {
        self.link.sender.packet_on_stream(dial, packet)
    }

    /// The next packet the relay passes, and its dial.
    pub async fn packet(&mut self) -> (DialId, Vec<u8>) {
        let (dial, packet, _) = self.packet_as_carried().await;
        (dial, packet)
    }

    /// The next packet the relay passes, its dial, and how it came.
    pub async fn packet_as_carried(&mut self) -> (DialId, Vec<u8>, Carried) {
        match tokio::time::timeout(WAIT, self.link.receiver.next()).await.expect("no packet came") {
            Ok(Received::Packet(dial, packet, carried)) => (dial, packet.to_vec(), carried),
            other => panic!("{other:?} where a packet was expected"),
        }
    }

    /// What the relay says next; `None` once it hung up. A relay of this
    /// build sends no kind it doesn't know.
    pub async fn said(&mut self) -> Option<FromRelay> {
        match tokio::time::timeout(WAIT, self.link.receiver.next()).await.expect("the relay said nothing") {
            Ok(Received::Control(frame)) => Some(frame),
            Ok(Received::Packet(dial, ..)) => panic!("a packet on {dial:?} where a frame was expected"),
            Ok(Received::Unknown { kind, .. }) => panic!("a frame of unknown kind {kind}"),
            Err(_) => None,
        }
    }
}

/// A link to the relay `at`, and what its TLS session exported.
async fn link(at: &At) -> Result<(Link<ToRelay, FromRelay>, Exported), Unopened> {
    let endpoint = match &at.over {
        Over::Tcp => return link_over_tcp(at).await,
        Over::UdpOn(endpoint) => endpoint.clone(),
        Over::Udp => {
            let from = if at.address.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
            quinn::Endpoint::client(SocketAddr::new(from, 0)).expect("a UDP socket for QUIC")
        }
    };
    let tls = check::tls(&at.check, quic_names(&at.offers)).expect("TLS for QUIC");
    let connection = quic::connect(&endpoint, at.address, &at.host, tls).await.map_err(Unopened::Connecting)?;
    quic::accept(&connection).await.map_err(Unopened::Accepting)
}

/// A link to the relay `at` over TLS on TCP.
async fn link_over_tcp(at: &At) -> Result<(Link<ToRelay, FromRelay>, Exported), Unopened> {
    let stream = tokio::net::TcpStream::connect(at.address).await.map_err(Unopened::Tcp)?;
    let tls = check::tls(&at.check, vec![upgrade::ALPN.to_vec()]).expect("TLS for TCP");
    tcp::over_stream(stream, &at.host, at.address.port(), tls, &at.offers).await.map_err(Unopened::Opening)
}

impl Unopened {
    /// What happened, in words for a test's failure.
    pub fn words(&self) -> String {
        match self {
            Unopened::Connecting(quic::Connecting::Setup(why)) => why.clone(),
            Unopened::Connecting(quic::Connecting::Start(e)) => format!("starting QUIC: {e}"),
            Unopened::Connecting(quic::Connecting::Connection(e)) => format!("QUIC: {e}"),
            Unopened::Accepting(accepting) => accepting_words(accepting),
            Unopened::Tcp(e) => format!("TCP: {e}"),
            Unopened::Opening(opening) => opening_words(opening),
            Unopened::NoChallenge => "the relay didn't start with a challenge".to_string(),
        }
    }
}

/// What failed once QUIC connected, in words.
fn accepting_words(accepting: &quic::Accepting) -> String {
    match accepting {
        quic::Accepting::Connection(e) => format!("the relay's stream: {e}"),
        quic::Accepting::Export => "the TLS session exported nothing".to_string(),
        quic::Accepting::NoMajorInCommon(majors) => format!("no major in common: {majors}"),
        quic::Accepting::NotMajors(why) => format!("no major in common, and its majors unread: {why:?}"),
        quic::Accepting::Unsettled => "no relay protocol settled".to_string(),
    }
}

/// What failed in TLS over TCP, in words.
fn opening_words(opening: &tcp::Opening) -> String {
    match opening {
        tcp::Opening::Name(why) => why.clone(),
        tcp::Opening::Tls(e) => format!("TLS: {e}"),
        tcp::Opening::Request(e) => format!("the request: {e}"),
        tcp::Opening::Answer(e) => format!("the answer: {e:?}"),
        tcp::Opening::Switch(e) => format!("not switched: {e:?}"),
        tcp::Opening::Export(e) => format!("the TLS session exported nothing: {e}"),
    }
}
