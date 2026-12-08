//! A quiet place: one whose holder went quiet. Gone silent, or its transport
//! failed, its machine may have moved, so the place waits for it to take
//! it over,
//! its listening and dials kept, until the relay's grace after its holder
//! was last heard. It ends sooner when its key's listener comes back on
//! another connection ([`Table::listen`]), when its key's count is full
//! ([`Table::end_longest_quiet`]), or when the relay is full and its
//! range is over its fair share (the relay's admission ends its slot).
//! Its holder's slot in the relay's admission is kept meanwhile, so a
//! quiet place counts as its holder did.

use super::{Connection, ConnectionId, Ending, Table, Telling};
use std::time::{Duration, Instant};
use yori_relay_protocol::key::Key;

impl Table {
    /// The transport connection `ending` tells of went quiet, last heard
    /// `heard`: if it still holds `id`'s place, the place waits for a
    /// take-over until the time that comes back.
    pub fn holder_gone(&mut self, id: ConnectionId, ending: &Ending, heard: Instant) -> Option<Instant> {
        let grace = self.place_grace;
        let connection = self.held_by(id, ending)?;
        connection.quiet_since = Some(heard);
        connection.kept_until(grace)
    }

    /// How many of `key`'s places are quiet.
    pub fn quiet_places(&self, key: Key) -> u32 {
        let of_key = self.of_key.get(&key).into_iter().flatten();
        let quiet =
            of_key.filter(|id| self.connections.get(id).is_some_and(|connection| connection.quiet_since.is_some()));
        quiet.count() as u32
    }

    /// End `key`'s place that has been quiet longest, to make room for a
    /// new connection of that key: what its dials' other ends are to be
    /// told. `None` when none of the key's places is quiet.
    pub fn end_longest_quiet(&mut self, key: Key) -> Option<Vec<Telling>> {
        let of_key = self.of_key.get(&key)?;
        let quiet = of_key.iter().filter_map(|id| Some((*id, self.connections.get(id)?.quiet_since?)));
        let (longest, _) = quiet.min_by_key(|(_, since)| *since)?;
        Some(self.end_quiet(longest))
    }

    /// End the place `listener` listens from, if it is quiet,
    /// so another connection of its key may listen: what its dials' other
    /// ends are to be told. `None` when its holder is there.
    pub(super) fn end_quiet_listener(&mut self, listener: ConnectionId) -> Option<Vec<Telling>> {
        self.connections.get(&listener)?.quiet_since?;
        Some(self.end_quiet(listener))
    }

    /// End the quiet place `id` at once, as on `Leaving`, and stop its
    /// task waiting for it, so its admission slot is given back too.
    fn end_quiet(&mut self, id: ConnectionId) -> Vec<Telling> {
        if let Some(connection) = self.connections.get(&id) {
            connection.holder.ending.notify_one();
        }
        self.forget(id)
    }
}

impl Connection {
    /// Until when it waits for a take-over, if its holder went quiet.
    fn kept_until(&self, grace: Duration) -> Option<Instant> {
        self.quiet_since.map(|since| since + grace)
    }

    /// Whether it may still be taken over `now`: its holder is there, or
    /// went quiet less than `grace` ago.
    pub(super) fn is_kept_at(&self, now: Instant, grace: Duration) -> bool {
        self.kept_until(grace).is_none_or(|until| now < until)
    }
}
