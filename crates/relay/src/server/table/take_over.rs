//! Taking a place over: which
//! place a take-over's claim proves, handing it to the new holder, and
//! what becomes of it once that holder says it holds its secret.

use super::{Connection, ConnectionId, Ending, Holder, Table};
use crate::server::fair_pool::Entry;
use std::sync::Arc;
use std::time::Instant;
use yori_relay_protocol::frame::{FromRelay, PLACE_DIALS, PlaceDial};
use yori_relay_protocol::key::Key;
use yori_relay_protocol::proof::Exported;
use yori_relay_protocol::take_over::{Claim, Secret};

impl Table {
    /// The place `claim` names, if the secret that names it proves the
    /// claim, made on the transport connection that exported `exported`:
    /// the place, and that secret. Only a place that is there `now` (one
    /// waiting for a take-over only within its grace), of the key proved
    /// beside it, and for a claim numbered after the take-over that gave
    /// it its holder. One proof is checked, whatever else the key holds.
    pub fn taken_over(
        &self,
        key: Key,
        claim: &Claim,
        exported: &Exported,
        now: Instant,
    ) -> Option<(ConnectionId, Secret)> {
        let id = *self.by_place.get(&claim.place)?;
        let kept = |connection: &&Connection| connection.key == key && connection.is_kept_at(now, self.place_grace);
        let connection = self.connections.get(&id).filter(kept)?;
        let named = connection.secrets().find(|secret| secret.place() == claim.place)?;
        (claim.number > connection.taken_by && named.proved_by(&claim.proof, exported)).then_some((id, named))
    }

    /// The admission slot of the transport connection that holds `id`'s
    /// place now: which a take-over of it may take the place of (#243).
    pub fn holder_admission(&self, id: ConnectionId) -> Option<Entry> {
        self.connections.get(&id).map(|connection| connection.holder.admission)
    }

    /// `holder` takes `id`'s place over: its listening and every dial
    /// stay, with their numbers and as they are, and the transport
    /// connection that held it is told it is done. What is said to the
    /// place from now on goes to `holder`, which is to be told what the
    /// place has ([`Table::place_of`]).
    ///
    /// The take-over numbered `number` proved the secret `proved`: the
    /// place takes it over too until `holder` says it holds its own.
    pub fn hand_over(&mut self, id: ConnectionId, holder: Holder, number: u32, proved: Secret) {
        let Some(connection) = self.connections.get_mut(&id) else { return };
        let given = holder.secret;
        let done = std::mem::replace(&mut connection.holder, holder);
        done.ending.notify_one();
        let forgotten = [Some(done.secret), connection.before].into_iter().flatten().filter(|secret| *secret != proved);
        let forgotten: Vec<Secret> = forgotten.collect();
        (connection.taken_by, connection.before, connection.quiet_since) = (number, Some(proved), None);
        for secret in forgotten {
            self.by_place.remove(&secret.place());
        }
        self.by_place.insert(given.place(), id);
    }

    /// What `id`'s place has, as [`FromRelay::Place`] says it: whether it
    /// listens, and each of its dials as it is, a frame for each
    /// [`PLACE_DIALS`] of them. So the connection that took it over learns
    /// what the one before heard and it may not have: a dial ended
    /// meanwhile, an answer to a dial it asked for, one made to it.
    pub fn place_of(&self, id: ConnectionId) -> Vec<FromRelay> {
        let Some(connection) = self.connections.get(&id) else { return Vec::new() };
        let listening = self.listeners.get(&connection.key) == Some(&id);
        let dials: Vec<PlaceDial> = connection.dials.iter().map(|(dial, near)| near.as_place_dial(*dial)).collect();
        let mut chunks: Vec<&[PlaceDial]> = dials.chunks(PLACE_DIALS).collect();
        if chunks.is_empty() {
            chunks.push(&[]);
        }
        let last = chunks.len() - 1;
        let frame = |(at, chunk): (usize, &&[PlaceDial])| FromRelay::Place {
            listening,
            dials: chunk.to_vec(),
            more: at < last,
        };
        chunks.iter().enumerate().map(frame).collect()
    }

    /// The transport connection `ending` tells of has heard `Proved`: if
    /// it holds `id`'s place, only the secret it was given takes the place
    /// over from now on.
    pub fn holds_secret(&mut self, id: ConnectionId, ending: &Ending) {
        let Some(before) = self.held_by(id, ending).and_then(|connection| connection.before.take()) else { return };
        self.by_place.remove(&before.place());
    }

    /// Tests: the place of `key`, and what tells the transport connection
    /// that holds it now that another took it over.
    #[cfg(test)]
    pub fn holding_of(&self, key: Key) -> Option<(ConnectionId, Ending)> {
        let id = *self.of_key.get(&key)?.first()?;
        Some((id, self.connections.get(&id)?.holder.ending.clone()))
    }

    /// Whether the transport connection `ending` tells of holds `id`'s
    /// place now: only it acts on the place.
    pub fn holds(&self, id: ConnectionId, ending: &Ending) -> bool {
        self.connections.get(&id).is_some_and(|connection| connection.is_held_by(ending))
    }

    /// `id`'s place, while the transport connection `ending` tells of
    /// holds it.
    pub(super) fn held_by(&mut self, id: ConnectionId, ending: &Ending) -> Option<&mut Connection> {
        self.connections.get_mut(&id).filter(|connection| connection.is_held_by(ending))
    }
}

impl Connection {
    /// Whether the transport connection `ending` tells of holds it.
    pub(super) fn is_held_by(&self, ending: &Ending) -> bool {
        Arc::ptr_eq(&self.holder.ending, ending)
    }

    /// The secrets that take it over: its holder's, and the one its last
    /// take-over proved until the holder holds its own.
    pub(super) fn secrets(&self) -> impl Iterator<Item = Secret> {
        std::iter::once(self.holder.secret).chain(self.before)
    }
}
