//! What a relay counts, which is all it logs: how many,
//! never whose. No key and no address is ever part of a count or a line.

use super::admission::{AdmissionCounts, Limit};
use std::sync::atomic::{AtomicU64, Ordering};

/// A relay's counts so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Connections that proved a key and are there now.
    pub connections: u64,
    /// Keys listened for now.
    pub listening: u64,
    /// Dials there now.
    pub dials: u64,
    /// Quiet places now: places whose holder went quiet, kept for their
    /// machine to take over from where it is now.
    pub quiet: u64,
    /// Ranges of addresses remembered now: those holding connections or
    /// refusals, and those whose rates are still owed.
    pub ranges: u64,
    /// Packets passed on, and their bytes.
    pub packets: u64,
    pub bytes: u64,
    /// Packets held back for a key past its limits before they passed.
    pub held: u64,
    /// Packets for no open dial, or for a connection that takes no more.
    pub dropped: u64,
    /// Connections, proofs, listens and dials turned away.
    pub refused: u64,
    /// Of the connections turned away, those the relay had no place for
    /// (`[relay] connections`), those a range of whose had as many
    /// unproved as it may (`unproved`), those a range of whose started
    /// them faster than it may (`handshakes_per_second`), those the relay
    /// started too many for (`[relay] handshakes_per_second`), those a
    /// range of whose held its fair share while the relay was nearly full
    /// (`[relay] fair_shares`), those from a range the relay had no room
    /// to remember (`[relay] ranges`), and those the relay had as many
    /// unproved for as it may (`[relay] unproved`), with none it could end
    /// to make room.
    pub full: u64,
    pub unproved: u64,
    pub too_fast: u64,
    pub relay_too_fast: u64,
    pub over_share: u64,
    pub unremembered: u64,
    pub relay_unproved: u64,
    /// Unproved connections ended to make room for one from a range with
    /// fewer.
    pub unproved_ended: u64,
    /// Of the connections turned away, those that went away before
    /// proving anything: a race's loser, or a take-over its machine gave
    /// up as it moved again.
    pub gone_unproved: u64,
    /// Quiet places of ranges over their fair share ended to make room
    /// for a new connection at a full relay.
    pub quiet_ended: u64,
    /// Connections whose place another of the same machine's took over
    /// from a new network.
    pub taken_over: u64,
    /// Places ended at once by their machine's `Leaving`.
    pub left: u64,
    /// Quiet places ended because their key's listener came back on
    /// another connection.
    pub listener_back: u64,
    /// Quiet places ended to make room for a new connection of their key,
    /// whose count was full.
    pub quiet_ended_for_key: u64,
    /// Control frames of kinds this relay doesn't know, from proved
    /// machines holding their places: each answered `NotUnderstood`.
    pub unknown: u64,
}

impl Counts {
    /// Every count with its field's name, as the counts socket says them: the
    /// one list of the names. Taken apart with no `..`, so a new count fails to
    /// build until it is here.
    pub fn named(&self) -> Vec<(&'static str, u64)> {
        let Counts {
            connections,
            listening,
            dials,
            quiet,
            ranges,
            packets,
            bytes,
            held,
            dropped,
            refused,
            full,
            unproved,
            too_fast,
            relay_too_fast,
            over_share,
            unremembered,
            relay_unproved,
            unproved_ended,
            gone_unproved,
            quiet_ended,
            taken_over,
            left,
            listener_back,
            quiet_ended_for_key,
            unknown,
        } = *self;
        vec![
            ("connections", connections),
            ("listening", listening),
            ("dials", dials),
            ("quiet", quiet),
            ("ranges", ranges),
            ("packets", packets),
            ("bytes", bytes),
            ("held", held),
            ("dropped", dropped),
            ("refused", refused),
            ("full", full),
            ("unproved", unproved),
            ("too_fast", too_fast),
            ("relay_too_fast", relay_too_fast),
            ("over_share", over_share),
            ("unremembered", unremembered),
            ("relay_unproved", relay_unproved),
            ("unproved_ended", unproved_ended),
            ("gone_unproved", gone_unproved),
            ("quiet_ended", quiet_ended),
            ("taken_over", taken_over),
            ("left", left),
            ("listener_back", listener_back),
            ("quiet_ended_for_key", quiet_ended_for_key),
            ("unknown", unknown),
        ]
    }

    /// These counts as the counts socket answers them: `name=value` for
    /// each, by [`Counts::named`], separated by spaces, totals since the
    /// relay started.
    pub fn answer(&self) -> String {
        let named = self.named().into_iter().map(|(name, value)| format!("{name}={value}"));
        named.collect::<Vec<_>>().join(" ")
    }

    /// One log line of these counts, since `before`.
    pub(crate) fn line(&self, before: &Counts) -> String {
        format!(
            "{} connections, {} listening, {} dials, {} quiet places, {} address ranges remembered; since this was last said: {} packets ({} bytes) passed, {} held back, {} dropped, {} turned away ({} with the relay full, {} with their address's unproved full, {} with their address too fast, {} with the relay starting all it may, {} with their address holding its share, {} with the relay remembering all the addresses it may, {} with the relay's unproved full, {} gone before proving anything), {} unproved ended to make room, {} quiet places ended to make room, {} taken over, {} left, {} quiet places ended for their listener, {} quiet places ended for their key, {} frames of kinds this relay doesn't know",
            self.connections,
            self.listening,
            self.dials,
            self.quiet,
            self.ranges,
            self.packets - before.packets,
            self.bytes - before.bytes,
            self.held - before.held,
            self.dropped - before.dropped,
            self.refused - before.refused,
            self.full - before.full,
            self.unproved - before.unproved,
            self.too_fast - before.too_fast,
            self.relay_too_fast - before.relay_too_fast,
            self.over_share - before.over_share,
            self.unremembered - before.unremembered,
            self.relay_unproved - before.relay_unproved,
            self.gone_unproved - before.gone_unproved,
            self.unproved_ended - before.unproved_ended,
            self.quiet_ended - before.quiet_ended,
            self.taken_over - before.taken_over,
            self.left - before.left,
            self.listener_back - before.listener_back,
            self.quiet_ended_for_key - before.quiet_ended_for_key,
            self.unknown - before.unknown,
        )
    }
}

/// How many of each there are at a relay now.
pub(crate) struct Sizes {
    pub connections: usize,
    pub listening: usize,
    pub dials: usize,
    pub quiet: usize,
}

/// The counts that only ever go up, as the connections' tasks add to
/// them.
#[derive(Default)]
pub(crate) struct Counted {
    packets: AtomicU64,
    bytes: AtomicU64,
    held: AtomicU64,
    dropped: AtomicU64,
    refused: AtomicU64,
    full: AtomicU64,
    unproved: AtomicU64,
    too_fast: AtomicU64,
    relay_too_fast: AtomicU64,
    over_share: AtomicU64,
    unremembered: AtomicU64,
    relay_unproved: AtomicU64,
    taken_over: AtomicU64,
    left: AtomicU64,
    listener_back: AtomicU64,
    quiet_ended_for_key: AtomicU64,
    unknown: AtomicU64,
}

impl Counted {
    pub fn passed(&self, bytes: usize) {
        self.packets.fetch_add(1, Ordering::Relaxed);
        self.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub fn held(&self) {
        self.held.fetch_add(1, Ordering::Relaxed);
    }

    pub fn dropped(&self) {
        self.dropped.fetch_add(1, Ordering::Relaxed);
    }

    pub fn refused(&self) {
        self.refused.fetch_add(1, Ordering::Relaxed);
    }

    /// A new connection turned away at `limit`.
    pub fn turned_away(&self, limit: Limit) {
        self.refused();
        match limit {
            Limit::Connections => self.full.fetch_add(1, Ordering::Relaxed),
            Limit::Unproved => self.unproved.fetch_add(1, Ordering::Relaxed),
            Limit::TooFast => self.too_fast.fetch_add(1, Ordering::Relaxed),
            Limit::RelayTooFast => self.relay_too_fast.fetch_add(1, Ordering::Relaxed),
            Limit::Share => self.over_share.fetch_add(1, Ordering::Relaxed),
            Limit::Unremembered => self.unremembered.fetch_add(1, Ordering::Relaxed),
            Limit::RelayUnproved => self.relay_unproved.fetch_add(1, Ordering::Relaxed),
        };
    }

    pub fn taken_over(&self) {
        self.taken_over.fetch_add(1, Ordering::Relaxed);
    }

    pub fn left(&self) {
        self.left.fetch_add(1, Ordering::Relaxed);
    }

    pub fn listener_back(&self) {
        self.listener_back.fetch_add(1, Ordering::Relaxed);
    }

    pub fn quiet_ended_for_key(&self) {
        self.quiet_ended_for_key.fetch_add(1, Ordering::Relaxed);
    }

    pub fn unknown(&self) {
        self.unknown.fetch_add(1, Ordering::Relaxed);
    }

    /// These counts, with what is there now, and what the relay's
    /// admission counts: the ranges it remembers, the unproved connections
    /// it turned away, which count among those turned away, and the quiet
    /// places it ended to make room.
    pub fn with(&self, there: Sizes, admitted: AdmissionCounts) -> Counts {
        Counts {
            connections: there.connections as u64,
            listening: there.listening as u64,
            dials: there.dials as u64,
            quiet: there.quiet as u64,
            ranges: admitted.ranges as u64,
            packets: self.packets.load(Ordering::Relaxed),
            bytes: self.bytes.load(Ordering::Relaxed),
            held: self.held.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
            refused: self.refused.load(Ordering::Relaxed)
                + admitted.turned_away.ended
                + admitted.turned_away.gone_unproved,
            full: self.full.load(Ordering::Relaxed),
            unproved: self.unproved.load(Ordering::Relaxed),
            too_fast: self.too_fast.load(Ordering::Relaxed),
            relay_too_fast: self.relay_too_fast.load(Ordering::Relaxed),
            over_share: self.over_share.load(Ordering::Relaxed),
            unremembered: self.unremembered.load(Ordering::Relaxed),
            relay_unproved: self.relay_unproved.load(Ordering::Relaxed),
            unproved_ended: admitted.turned_away.ended,
            gone_unproved: admitted.turned_away.gone_unproved,
            quiet_ended: admitted.quiet_ended,
            taken_over: self.taken_over.load(Ordering::Relaxed),
            left: self.left.load(Ordering::Relaxed),
            listener_back: self.listener_back.load(Ordering::Relaxed),
            quiet_ended_for_key: self.quiet_ended_for_key.load(Ordering::Relaxed),
            unknown: self.unknown.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_every_count_since_the_last() {
        let before = Counts {
            refused: 2,
            relay_unproved: 1,
            unproved_ended: 1,
            gone_unproved: 1,
            quiet_ended_for_key: 1,
            unknown: 2,
            ..Counts::default()
        };
        let now = Counts {
            refused: 9,
            relay_unproved: 4,
            unproved_ended: 3,
            gone_unproved: 4,
            unremembered: 5,
            ranges: 12,
            quiet: 2,
            quiet_ended: 6,
            quiet_ended_for_key: 4,
            unknown: 7,
            ..Counts::default()
        };
        let line = now.line(&before);
        assert!(line.contains(", 2 quiet places, 12 address ranges remembered;"), "{line}");
        assert!(line.contains("7 turned away ("), "{line}");
        assert!(line.contains("3 with the relay's unproved full, 3 gone before proving anything)"), "{line}");
        assert!(line.contains(", 2 unproved ended to make room, 6 quiet places ended to make room,"), "{line}");
        assert!(line.contains("5 with the relay remembering all the addresses it may"), "{line}");
        assert!(
            line.ends_with(", 3 quiet places ended for their key, 5 frames of kinds this relay doesn't know"),
            "{line}"
        );
    }
}
