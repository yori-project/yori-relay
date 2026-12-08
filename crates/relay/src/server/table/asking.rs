//! The dials a place asks for: how fast it may ask, and
//! how long each waits for its listener, kept with the place whichever
//! connection holds it, so a take-over starts no fresh burst and leaves no
//! dial waiting for ever.

use super::{ConnectionId, Table, Telling};
use crate::server::bucket::Rate;
use std::time::{Duration, Instant};

/// How fast one place may make dials, whatever the limits file says: each
/// dial is a word to a listener, who is not to be flooded with them.
pub(super) const DIALS: Rate = Rate { per_second: 4.0, burst: 16.0 };

impl Table {
    /// Whether `id`'s place may make one more dial `now`, which it then
    /// counts.
    pub fn spends_a_dial(&mut self, id: ConnectionId, now: Instant) -> bool {
        self.connections.get_mut(&id).is_some_and(|connection| connection.dialing.take_if_there(1.0, DIALS, now))
    }

    /// When the oldest dial `id`'s place asked for, and hasn't given up,
    /// was asked.
    pub fn oldest_asked(&self, id: ConnectionId) -> Option<Instant> {
        self.connections.get(&id)?.asked.front().map(|(at, _)| *at)
    }

    /// The oldest dial `id`'s place asked for, if it has waited `within`
    /// by `now`: its ask, and, if its listener still hasn't accepted it,
    /// what that listener is to be told now that it is gone.
    pub fn give_up_unanswered(
        &mut self,
        id: ConnectionId,
        within: Duration,
        now: Instant,
    ) -> Option<(u32, Option<Telling>)> {
        let asked = &mut self.connections.get_mut(&id)?.asked;
        let (_, ask) = asked.pop_front_if(|(at, _)| *at + within <= now)?;
        Some((ask, self.take_back(id, ask)))
    }
}
