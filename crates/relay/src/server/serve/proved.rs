//! What a proved connection says, acted on while it holds its place: listening,
//! dials and their answers, packets passed on, its key's limits, a word
//! that it holds its secret, and its leaving; a frame of a kind this relay
//! doesn't know is answered `NotUnderstood`. Once another connection
//! holds its place it acts on it no more.

use super::super::Shared;
use super::super::table::{Asked, Table, Telling};
use super::{FRAME_BYTES, Holding, LIMITING_SAID_EVERY, Went, tell};
use std::cell::Cell;
use std::net::SocketAddr;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::Instant;
use yori_relay_protocol::frame::{DialId, DialRefused, FromRelay, ToRelay};
use yori_relay_protocol::key::Key;
use yori_relay_protocol::link::{Carried, Received, Sender};

/// A connection that proved a key and holds a place.
pub(super) struct Proved {
    relay: Arc<Shared>,
    holding: Holding,
    sender: Sender<FromRelay>,
    /// Where this relay last saw it.
    address: Cell<SocketAddr>,
    /// When it last sent anything.
    pub(super) heard: Instant,
    limiting_said: Option<Instant>,
}

impl Proved {
    pub(super) fn new(relay: Arc<Shared>, holding: Holding, sender: Sender<FromRelay>, address: SocketAddr) -> Self {
        Proved { relay, holding, sender, address: Cell::new(address), heard: Instant::now(), limiting_said: None }
    }

    /// Act on what the connection sent, once its key's limits let it
    /// through. `Break`: it is done with, its place ended with it if it
    /// said `Leaving`; it is hung up on if it said what it never should, or
    /// its place is another connection's now.
    pub(super) async fn hear(&mut self, received: Received<ToRelay>) -> ControlFlow<Went> {
        self.hold_back(match &received {
            Received::Packet(_, packet, _) => FRAME_BYTES + packet.len(),
            Received::Control(_) => FRAME_BYTES,
            Received::Unknown { length, .. } => FRAME_BYTES + length,
        })
        .await;
        match received {
            Received::Packet(dial, packet, carried) => {
                self.pass(dial, &packet, carried);
                ControlFlow::Continue(())
            }
            Received::Control(frame) => {
                self.holding(|table| self.act(table, frame)).unwrap_or_else(|| self.superseded())
            }
            Received::Unknown { kind, .. } => {
                self.holding(|_| self.not_understood(kind)).unwrap_or_else(|| self.superseded())
            }
        }
    }

    /// What a connection whose place another holds now said: it is hung
    /// up on.
    fn superseded(&self) -> ControlFlow<Went> {
        self.relay.counted.refused();
        ControlFlow::Break(Went::Done)
    }

    /// A frame of `kind`, which this relay doesn't know, from a newer
    /// machine: it is told so, and the connection goes on.
    fn not_understood(&self, kind: u32) -> ControlFlow<Went> {
        self.relay.counted.unknown();
        self.sender.control(FromRelay::NotUnderstood { kind });
        ControlFlow::Continue(())
    }

    /// `act` on the table while this connection holds its place: what a
    /// connection says once another holds its place is not acted on.
    fn holding<R>(&self, act: impl FnOnce(&mut Table) -> R) -> Option<R> {
        let mut table = self.relay.table.lock().unwrap();
        table.holds(self.holding.id, &self.holding.ending).then(|| act(&mut table))
    }

    /// Act on one control frame. `Break`: the connection is done with, as
    /// it left or said what is never sent here.
    fn act(&self, table: &mut Table, frame: ToRelay) -> ControlFlow<Went> {
        let id = self.holding.id;
        match frame {
            ToRelay::Prove { .. } => return ControlFlow::Break(Went::Done),
            ToRelay::Leaving => {
                // Ended under the same lock that found it holding the
                // place, so nothing takes the place over in between; counted
                // before its dials' far ends are told, so a count asked once
                // they heard includes it.
                let gone = table.remove(id, &self.holding.ending);
                self.relay.counted.left();
                tell(gone);
                return ControlFlow::Break(Went::Done);
            }
            ToRelay::Listen => self.listen(table),
            ToRelay::Dial { ask, to } => self.dial(table, ask, to),
            ToRelay::Cancel { ask } => tell(table.take_back(id, ask)),
            ToRelay::Accept { dial } => tell(table.accept(id, dial)),
            ToRelay::HangUp { dial } => tell(table.hang_up(id, dial)),
            ToRelay::HoldsSecret => table.holds_secret(id, &self.holding.ending),
            ToRelay::Ping => {
                self.address.set(self.sender.remote().map_or(self.address.get(), super::super::canonical));
                self.sender.control(FromRelay::Pong { address: self.address.get() });
            }
        }
        ControlFlow::Continue(())
    }

    fn listen(&self, table: &mut Table) {
        let listening = table.listen(self.holding.id);
        self.sender.control(match listening {
            Ok(ended) => {
                if let Some(ended) = ended {
                    self.relay.counted.listener_back();
                    tell(ended);
                }
                FromRelay::Listening
            }
            Err(why) => {
                self.relay.counted.refused();
                FromRelay::NotListening(why)
            }
        });
    }

    fn dial(&self, table: &mut Table, ask: u32, to: [u8; 32]) {
        match self.arrive(table, ask, to) {
            Ok(arrived) => tell([arrived]),
            Err(why) => {
                self.relay.counted.refused();
                self.sender.control(FromRelay::NotDialed { ask, why });
            }
        }
    }

    /// Make the dial asked for with `ask`: what its listener is to be
    /// told.
    fn arrive(&self, table: &mut Table, ask: u32, to: [u8; 32]) -> Result<Telling, DialRefused> {
        let now = Instant::now();
        if !table.spends_a_dial(self.holding.id, now) {
            return Err(DialRefused::TooManyDials);
        }
        // Bytes that are no key are a key nobody listens for.
        let to = Key::from_bytes(to).map_err(|_| DialRefused::NobodyListening)?;
        let limits = self.relay.limits.borrow().key;
        table.dial(self.holding.id, Asked { ask, to, from: self.address.get() }, &limits, now)
    }

    /// When the oldest dial the place asked for is given up, if its
    /// listener hasn't accepted it by then.
    pub(super) fn unanswered_at(&self) -> Option<Instant> {
        let oldest = self.holding(|table| table.oldest_asked(self.holding.id)).flatten();
        oldest.map(|at| at + self.relay.timers.accepted_within)
    }

    /// The oldest dial the place asked for has had its time: if its
    /// listener still hasn't accepted it, it is gone, and both ends are
    /// told.
    pub(super) fn give_up_unanswered(&self) {
        let (id, within) = (self.holding.id, self.relay.timers.accepted_within);
        let given_up = self.holding(|table| table.give_up_unanswered(id, within, Instant::now())).flatten();
        let Some((ask, Some(listener))) = given_up else { return };
        self.relay.counted.refused();
        tell([listener]);
        self.sender.control(FromRelay::NotDialed { ask, why: DialRefused::NoAnswer });
    }

    /// Pass a packet to the other end of its dial, while this connection
    /// holds its place, the way it came: one sent on the stream is never
    /// lost there (a listener's closes before it leaves), so it isn't put
    /// in a datagram that may be.
    fn pass(&self, dial: DialId, packet: &[u8], carried: Carried) {
        let far = self.holding(|table| table.far(self.holding.id, dial)).flatten();
        let passed = far.is_some_and(|(sender, far_dial)| match carried {
            Carried::Datagram => sender.packet(far_dial, packet),
            Carried::Stream => sender.packet_on_stream(far_dial, packet),
        });
        if passed {
            self.relay.counted.passed(packet.len());
        } else {
            self.relay.counted.dropped();
        }
    }

    /// Wait until this key may send `bytes` more. Nothing else of this
    /// connection is read meanwhile, so everything it sends past its
    /// limits waits with it (and, past what the transport keeps, is
    /// dropped as a network drops it). The wait is short: a rate is never
    /// less than a packet a second ([`super::limits`]), so no connection
    /// goes silent over it.
    async fn hold_back(&mut self, bytes: usize) {
        let limits = self.relay.limits.borrow().key;
        let wait = self.relay.usage.lock().unwrap().take(self.holding.key, bytes, &limits, Instant::now());
        if wait.is_zero() {
            return;
        }
        self.relay.counted.held();
        self.say_limiting();
        tokio::time::sleep(wait).await;
    }

    fn say_limiting(&mut self) {
        let now = Instant::now();
        if self.limiting_said.is_none_or(|said| now.duration_since(said) >= LIMITING_SAID_EVERY) {
            self.limiting_said = Some(now);
            self.sender.control(FromRelay::Limiting);
        }
    }
}
