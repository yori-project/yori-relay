//! Who is at a relay now: the connections that proved a
//! key, which of them listens for its key, and the dials between them.
//! It lives only as long as the connections do: nothing here is kept
//! once a connection is gone.
//!
//! A connection's place is held by the transport connection that made it
//! until another of the same machine's takes it over from a new network
//! ([`Table::hand_over`]): the place, its
//! listening, its dials and their numbers stay as they were, and only who
//! is spoken to changes, so the other end of every dial notices nothing.
//! Until the new holder says it holds the secret it was given, the place
//! may also be taken over with the secret its take-over proved: its
//! machine may never have heard `Proved`. A place
//! whose holder went quiet waits for a take-over for the relay's grace
//! ([`quiet`]); one whose machine said `Leaving`, or whose holder the
//! relay hung up on, ends at once.
//!
//! A packet passes only on an open dial, from one of its two ends to the
//! other, so a connection gets nothing but what was dialed to it or the
//! answers to its own dials.
//!
//! Nothing here sends: each change gives back what to say, and to whom.

use super::bucket::Bucket;
use super::counts::Sizes;
use super::fair_pool::Entry;
use super::limits::KeyLimits;
use super::usage::KeySlot;
use asking::DIALS;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use yori_relay_protocol::capabilities::Capabilities;
use yori_relay_protocol::frame::{DialId, DialRefused, FromRelay, ListenRefused, MAX_PLACE_DIALS, PlaceDial};
use yori_relay_protocol::key::Key;
use yori_relay_protocol::link::Sender;
use yori_relay_protocol::take_over::{Place, Secret};

/// The dials one connection may have made at once, whatever the limits
/// file says: what a connection can make the relay keep is bounded.
pub(crate) const MAX_DIALS: usize = 256;

/// The dials a listener may have been told of and not accepted yet.
/// Past it a dial to its key is refused: a listener that answers nothing
/// is not made to hear of ever more.
pub(crate) const MAX_UNACCEPTED: usize = 32;

/// One connection at the relay, for as long as it lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ConnectionId(pub u64);

/// Something to say to a connection.
pub(crate) type Telling = (Sender<FromRelay>, FromRelay);

/// Told when another transport connection takes a place over: the one
/// that held it is done.
pub(crate) type Ending = Arc<tokio::sync::Notify>;

/// The transport connection that holds a place, and what it is known by.
pub(crate) struct Holder {
    pub sender: Sender<FromRelay>,
    /// What a later connection of the same machine takes the place over
    /// with.
    pub secret: Secret,
    pub ending: Ending,
    /// Its transport connection's slot in the relay's admission.
    pub admission: Entry,
    /// What its machine said in its proof it can do (none in legacy): what
    /// a protocol major adds is said to it only where these list it.
    #[cfg_attr(not(test), expect(dead_code, reason = "no capability is registered yet, so none decides what is said"))]
    pub capabilities: Capabilities,
}

/// A dial as it was asked for.
#[derive(Clone, Copy)]
pub(crate) struct Asked {
    /// What the dialer called its request.
    pub ask: u32,
    /// The key to reach.
    pub to: Key,
    /// Where the relay sees the dialer.
    pub from: SocketAddr,
}

pub(crate) struct Table {
    /// How long a place whose holder went quiet is kept, from when that
    /// holder was last heard.
    place_grace: Duration,
    connections: HashMap<ConnectionId, Connection>,
    /// The connections that proved each key.
    of_key: HashMap<Key, Vec<ConnectionId>>,
    /// The one connection that listens for each key.
    listeners: HashMap<Key, ConnectionId>,
    /// The place each secret that takes one over names
    /// ([`Secret::place`]): a take-over finds the one it means at once.
    by_place: HashMap<Place, ConnectionId>,
}

struct Connection {
    key: Key,
    holder: Holder,
    /// Its slot in its key's count, which a take-over keeps.
    _slot: KeySlot,
    dials: HashMap<DialId, Dial>,
    next_dial: u32,
    /// The number of the take-over that gave it its holder (0 for none):
    /// only a higher one takes it over.
    taken_by: u32,
    /// The secret that take-over proved, until the holder says it holds
    /// its own: a take-over may prove it too.
    before: Option<Secret>,
    /// When its holder, gone quiet, was last heard: it waits for a
    /// take-over until the grace after it.
    quiet_since: Option<Instant>,
    /// How fast it may make dials, whichever connection holds it.
    dialing: Bucket,
    /// The dials it asked for, oldest first, and when: each is given up
    /// if its listener hasn't accepted it in time.
    asked: VecDeque<(Instant, u32)>,
}

/// One end of a dial, as its connection knows it.
struct Dial {
    /// The other end: its connection, and the dial's number there.
    far: ConnectionId,
    far_dial: DialId,
    made: Made,
    /// The listener accepted it: packets pass.
    open: bool,
}

impl Dial {
    /// This end of the dial, numbered `dial` here, as a place taken over
    /// is told it ([`Table::place_of`]).
    fn as_place_dial(&self, dial: DialId) -> PlaceDial {
        match self.made {
            Made::Here { ask, .. } => PlaceDial::Asked { ask, dial, open: self.open },
            Made::There { from } => PlaceDial::Arrived { dial, address: from, open: self.open },
        }
    }
}

/// Which end of a dial this is.
enum Made {
    /// The end that asked for it, with `ask`, to reach the key `to`.
    Here { ask: u32, to: Key },
    /// The listener's end, dialed from `from` as the relay saw it.
    There { from: SocketAddr },
}

impl Connection {
    /// A dial number not in use on this connection.
    fn free_dial(&mut self) -> DialId {
        loop {
            let dial = DialId(self.next_dial);
            self.next_dial = self.next_dial.wrapping_add(1);
            if !self.dials.contains_key(&dial) {
                return dial;
            }
        }
    }

    /// The keys this connection has dialed.
    fn dialed(&self) -> impl Iterator<Item = Key> + '_ {
        self.dials.values().filter_map(|dial| match dial.made {
            Made::Here { to, .. } => Some(to),
            Made::There { .. } => None,
        })
    }

    /// The dials made to this connection that it hasn't accepted.
    fn unaccepted(&self) -> usize {
        self.dials.values().filter(|dial| matches!(dial.made, Made::There { .. }) && !dial.open).count()
    }

    /// The number of the dial this connection asked for with `ask`, while
    /// it isn't open.
    fn asked(&self, ask: u32) -> Option<DialId> {
        let asked = |dial: &Dial| !dial.open && matches!(dial.made, Made::Here { ask: its, .. } if its == ask);
        self.dials.iter().find(|(_, dial)| asked(dial)).map(|(number, _)| *number)
    }
}

impl Table {
    /// A table with nobody at the relay yet, which keeps a place whose
    /// holder went quiet for `place_grace`.
    pub fn new(place_grace: Duration) -> Table {
        Table {
            place_grace,
            connections: HashMap::new(),
            of_key: HashMap::new(),
            listeners: HashMap::new(),
            by_place: HashMap::new(),
        }
    }

    /// A connection that proved `key`, held by `holder`, counted in its
    /// key's connections by `slot`.
    pub fn add(&mut self, id: ConnectionId, key: Key, slot: KeySlot, holder: Holder, now: Instant) {
        self.by_place.insert(holder.secret.place(), id);
        let connection = Connection {
            key,
            holder,
            _slot: slot,
            dials: HashMap::new(),
            next_dial: 0,
            taken_by: 0,
            before: None,
            quiet_since: None,
            dialing: Bucket::full(DIALS, now),
            asked: VecDeque::new(),
        };
        self.connections.insert(id, connection);
        self.of_key.entry(key).or_default().push(id);
    }

    /// `id` listens for its key, unless another connection with a live
    /// holder does. A place of its key that listened and waits for a
    /// take-over ends for it, as on `Leaving`: what its dials' other ends
    /// are to be told comes back, when one did.
    pub fn listen(&mut self, id: ConnectionId) -> Result<Option<Vec<Telling>>, ListenRefused> {
        let Some(connection) = self.connections.get(&id) else { return Ok(None) };
        let key = connection.key;
        let ended = match self.listeners.get(&key) {
            Some(listener) if *listener != id => {
                Some(self.end_quiet_listener(*listener).ok_or(ListenRefused::AlreadyListening)?)
            }
            _ => None,
        };
        self.listeners.insert(key, id);
        Ok(ended)
    }

    /// `id` dials a key, `now`: the listener there is to be told someone
    /// arrived. The dial opens when it accepts.
    pub fn dial(
        &mut self,
        id: ConnectionId,
        asked: Asked,
        limits: &KeyLimits,
        now: Instant,
    ) -> Result<Telling, DialRefused> {
        let listener = self.may_dial(id, asked.to, limits)?;
        // Each end has a number of its own for the dial. (A connection may
        // dial the key it listens for itself: its two ends then get two
        // numbers, as `free_dial` never gives one twice running.)
        let near = self.connections.get_mut(&id).ok_or(DialRefused::NobodyListening)?.free_dial();
        let there = self.connections.get_mut(&listener).ok_or(DialRefused::NobodyListening)?;
        let far = there.free_dial();
        let made = Made::There { from: asked.from };
        there.dials.insert(far, Dial { far: id, far_dial: near, made, open: false });
        let telling = (there.holder.sender.clone(), FromRelay::Arrived { dial: far, address: asked.from });
        let here = self.connections.get_mut(&id).ok_or(DialRefused::NobodyListening)?;
        let made = Made::Here { ask: asked.ask, to: asked.to };
        here.dials.insert(near, Dial { far: listener, far_dial: far, made, open: false });
        here.asked.push_back((now, asked.ask));
        Ok(telling)
    }

    /// Whether `id` may make one more dial, to `to`: the listener it
    /// would reach.
    fn may_dial(&self, id: ConnectionId, to: Key, limits: &KeyLimits) -> Result<ConnectionId, DialRefused> {
        let connection = self.connections.get(&id).ok_or(DialRefused::NobodyListening)?;
        let listener = *self.listeners.get(&to).ok_or(DialRefused::NobodyListening)?;
        if connection.dialed().any(|dialed| dialed == to) {
            return Err(DialRefused::AlreadyDialed);
        }
        if connection.dialed().count() >= MAX_DIALS || connection.dials.len() >= MAX_PLACE_DIALS {
            return Err(DialRefused::TooManyDials);
        }
        if limits.machines.is_some_and(|machines| self.machines_with(connection.key, to) > machines.get() as usize) {
            return Err(DialRefused::TooManyMachines);
        }
        match self.connections.get(&listener) {
            Some(there) if there.unaccepted() < MAX_UNACCEPTED && there.dials.len() < MAX_PLACE_DIALS => Ok(listener),
            _ => Err(DialRefused::ListenerBusy),
        }
    }

    /// How many machines `key` would reach with one more, `to`: the keys
    /// dialed over every connection of `key`.
    fn machines_with(&self, key: Key, to: Key) -> usize {
        let of_key = self.of_key.get(&key).into_iter().flatten().filter_map(|id| self.connections.get(id));
        let mut reached: HashSet<Key> = of_key.flat_map(Connection::dialed).collect();
        reached.insert(to);
        reached.len()
    }

    /// The listener `id` accepts the dial it was told arrived: it is open
    /// at both ends, and the end that asked is to be told.
    pub fn accept(&mut self, id: ConnectionId, dial: DialId) -> Option<Telling> {
        let near = self.connections.get_mut(&id)?.dials.get_mut(&dial)?;
        if near.open || !matches!(near.made, Made::There { .. }) {
            return None;
        }
        near.open = true;
        let (far, far_dial) = (near.far, near.far_dial);
        let there = self.connections.get_mut(&far)?;
        let asked = there.dials.get_mut(&far_dial)?;
        asked.open = true;
        let Made::Here { ask, .. } = asked.made else { return None };
        Some((there.holder.sender.clone(), FromRelay::Dialed { ask, dial: far_dial }))
    }

    /// Where a packet from `id` on `dial` goes: the other end, if the
    /// dial is open.
    pub fn far(&self, id: ConnectionId, dial: DialId) -> Option<(Sender<FromRelay>, DialId)> {
        let near = self.connections.get(&id)?.dials.get(&dial)?;
        let there = self.connections.get(&near.far)?;
        near.open.then(|| (there.holder.sender.clone(), near.far_dial))
    }

    /// `id` is done with `dial`: it is gone at both ends, and the other
    /// end is to be told.
    pub fn hang_up(&mut self, id: ConnectionId, dial: DialId) -> Option<Telling> {
        let near = self.connections.get_mut(&id)?.dials.remove(&dial)?;
        self.end_far(&near)
    }

    /// The dial `id` asked for with `ask` is not to be, if the listener
    /// hasn't accepted it: it is gone at both ends, and the listener is
    /// to be told. `None` for one that is open, or was never made.
    pub fn take_back(&mut self, id: ConnectionId, ask: u32) -> Option<Telling> {
        let dial = self.connections.get(&id)?.asked(ask)?;
        self.hang_up(id, dial)
    }

    /// The transport connection told of by `ending` is over: if it still
    /// holds `id`'s place, so is that connection, its listening and every
    /// dial it was an end of, whose other ends are to be told. One whose
    /// place was taken over leaves it as it is.
    pub fn remove(&mut self, id: ConnectionId, ending: &Ending) -> Vec<Telling> {
        if !self.holds(id, ending) {
            return Vec::new();
        }
        self.forget(id)
    }

    /// `id`'s place is gone, whoever holds it: its listening and every
    /// dial it was an end of, whose other ends are to be told.
    fn forget(&mut self, id: ConnectionId) -> Vec<Telling> {
        let Some(connection) = self.connections.remove(&id) else { return Vec::new() };
        for secret in connection.secrets() {
            self.by_place.remove(&secret.place());
        }
        if self.listeners.get(&connection.key) == Some(&id) {
            self.listeners.remove(&connection.key);
        }
        if let Some(of_key) = self.of_key.get_mut(&connection.key) {
            of_key.retain(|other| *other != id);
            if of_key.is_empty() {
                self.of_key.remove(&connection.key);
            }
        }
        connection.dials.values().filter_map(|near| self.end_far(near)).collect()
    }

    /// Remove the other end of `near`, and say what its connection is to
    /// be told: that the dial it asked for wasn't made, or that the one
    /// it had is over.
    fn end_far(&mut self, near: &Dial) -> Option<Telling> {
        let there = self.connections.get_mut(&near.far)?;
        let far = there.dials.remove(&near.far_dial)?;
        let frame = match far.made {
            Made::Here { ask, .. } if !far.open => FromRelay::NotDialed { ask, why: DialRefused::NobodyListening },
            _ => FromRelay::Ended { dial: near.far_dial },
        };
        Some((there.holder.sender.clone(), frame))
    }

    /// How many connections, listeners, dials and quiet places there are
    /// now.
    pub fn sizes(&self) -> Sizes {
        let ends: usize = self.connections.values().map(|connection| connection.dials.len()).sum();
        let quiet = self.connections.values().filter(|connection| connection.quiet_since.is_some()).count();
        Sizes { connections: self.connections.len(), listening: self.listeners.len(), dials: ends / 2, quiet }
    }
}

mod asking;
mod quiet;
mod take_over;
#[cfg(test)]
mod tests;
