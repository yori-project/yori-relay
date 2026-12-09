//! A connection's handshake, its proof and how it is counted: the proof is its
//! first word, by a key, for this relay as it is now, on this connection; it is
//! then counted as the relay's admission asks, among its ranges' proved first,
//! then in its key's count, so a connection its range has no room for ends none
//! of its key's quiet places.

use super::super::Shared;
use super::super::admission::{AdmissionSlot, Proof};
use super::super::identity::Shown;
use super::super::limits::KeyLimits;
use super::super::usage::KeySlot;
use super::{Arriving, Handshaken, tell};
use yori_relay_protocol::capabilities::Capabilities;
use yori_relay_protocol::frame::{FromRelay, Refused, ToRelay};
use yori_relay_protocol::key::Key;
use yori_relay_protocol::link::{Link, Received};
use yori_relay_protocol::proof::Exported;
use yori_relay_protocol::proof::{self, Challenged, EXPORTED};
use yori_relay_protocol::take_over;

/// What became of a connection's handshake and proof.
pub(super) enum Admitted {
    /// It proved a key and is counted: where it came from and its slot
    /// are kept while it lasts.
    Proved(Box<Proven>, Arriving),
    /// Its proof wasn't taken: it is told why, then hung up on, holding
    /// its slot until it is gone.
    Refused(Box<Link<FromRelay, ToRelay>>, Refused, AdmissionSlot),
    /// It was ended to make room for another just as its proof came.
    Ended,
    /// It never got as far as a proof.
    Gone,
}

/// A connection that proved its key.
pub(super) struct Proven {
    pub(super) link: Link<FromRelay, ToRelay>,
    pub(super) key: Key,
    /// What its TLS session exports, which a take-over's proof is made
    /// over.
    pub(super) exported: Exported,
    pub(super) place: Place,
    /// Its secret, for a later connection to take its place over by.
    pub(super) secret: take_over::Secret,
    /// What its proof said its machine can do.
    pub(super) capabilities: Capabilities,
}

/// Where a proved connection is counted.
pub(super) enum Place {
    /// A place of its own, with its slot in its key's count.
    Own(KeySlot),
    /// The place of the connection whose secret `claim` proves. Not yet
    /// `counted` among its ranges' proved where one had no room: it is
    /// counted as it takes the place over, in the stead of the connection
    /// that held it there (#243).
    TakenOver { claim: take_over::Claim, counted: bool },
}

/// Finish the handshake, challenge the connection (listing no
/// capabilities: the registry has none yet), take its proof (one by a key,
/// for this relay as it is now, on this connection), and count it.
pub(super) async fn admit(relay: &Shared, handshake: impl Future<Output = Option<(Arriving, Handshaken)>>) -> Admitted {
    let Some((arriving, Handshaken { mut link, exported, shown })) = handshake.await else {
        return Admitted::Gone;
    };
    let (Ok(nonce), Ok(secret)) = (proof::challenge(), take_over::Secret::new()) else { return Admitted::Gone };
    link.sender.control(FromRelay::Challenge { nonce, capabilities: Capabilities::default() });
    let (key, takes_over, capabilities) = match proof_of(&mut link, &nonce, &exported, &shown).await {
        Ok(proved) => proved,
        Err(NotCounted::Refused(why)) => return Admitted::Refused(Box::new(link), why, arriving.slot),
        Err(NotCounted::Ended) => return Admitted::Ended,
        Err(NotCounted::Gone) => return Admitted::Gone,
    };
    match count(relay, &arriving.slot, key, takes_over) {
        Ok(place) => Admitted::Proved(Box::new(Proven { link, key, exported, place, secret, capabilities }), arriving),
        Err(NotCounted::Refused(why)) => Admitted::Refused(Box::new(link), why, arriving.slot),
        Err(NotCounted::Ended) => Admitted::Ended,
        Err(NotCounted::Gone) => Admitted::Gone,
    }
}

/// Why a connection's proof isn't counted.
enum NotCounted {
    /// It is told why, then hung up on.
    Refused(Refused),
    /// It was ended to make room for another just as its proof came.
    Ended,
    /// It said nothing more.
    Gone,
}

/// Read the connection's proof, its first word, of the `nonce` it was
/// challenged with, on the session that `exported` this, for the relay
/// as it is `shown`: the key it proved, the place it takes over, if one,
/// and what it said its machine can do.
async fn proof_of(
    link: &mut Link<FromRelay, ToRelay>,
    nonce: &[u8; EXPORTED],
    exported: &Exported,
    shown: &Shown,
) -> Result<(Key, Option<take_over::Claim>, Capabilities), NotCounted> {
    let (key, known, signature, takes_over, capabilities) = match link.receiver.next().await {
        Ok(Received::Control(ToRelay::Prove { key, relay, signature, takes_over, capabilities }))
            if capabilities.within_bounds() =>
        {
            (key, relay, signature, takes_over, capabilities)
        }
        // Anything else first, a proof listing capabilities past their
        // bounds and a frame of a kind this relay doesn't know too, is no
        // proof.
        Ok(_) => return Err(NotCounted::Refused(Refused::NotProved)),
        Err(_) => return Err(NotCounted::Gone),
    };
    let challenged = Challenged { nonce, relay: &known, exported };
    let proved = proof::proved(key, &signature, &challenged).filter(|_| shown.loaded.is(&known));
    let key = proved.ok_or(NotCounted::Refused(Refused::NotProved))?;
    Ok((key, takes_over, capabilities))
}

/// Count a connection that proved `key`: among its ranges' proved first,
/// then in its key's count, or in the place it takes over, which is
/// counted already; one that takes a place over from a range with no room
/// is counted as it does ([`Place::TakenOver`]).
fn count(
    relay: &Shared,
    slot: &AdmissionSlot,
    key: Key,
    takes_over: Option<take_over::Claim>,
) -> Result<Place, NotCounted> {
    let limits = *relay.limits.borrow();
    match (slot.prove(&limits), takes_over) {
        (Proof::Ended, _) => Err(NotCounted::Ended),
        (Proof::RangeFull, None) => Err(NotCounted::Refused(Refused::TooManyFromAddress)),
        (proof, Some(claim)) => Ok(Place::TakenOver { claim, counted: proof == Proof::Proved }),
        (Proof::Proved, None) => match key_slot(relay, key, &limits.key) {
            Some(key_slot) => Ok(Place::Own(key_slot)),
            None => {
                // Proved, so giving its slot back doesn't count it.
                relay.counted.refused();
                Err(NotCounted::Refused(Refused::TooManyConnections))
            }
        },
    }
}

/// A slot in `key`'s count for a new connection of it. When the count is
/// full, the key's quiet places give way to it, the longest quiet first: a
/// machine that crashed and came back is never kept out by its own old places.
/// They give way only when ending them makes room: past a count lowered below
/// what the key holds, none is ended and the connection is refused.
fn key_slot(relay: &Shared, key: Key, limits: &KeyLimits) -> Option<KeySlot> {
    // The table's lock is held throughout, so a slot a quiet place gives
    // back is this connection's. (The usage lock is taken inside it, as
    // everywhere: a place dropped from the table gives its slot back.)
    let mut table = relay.table.lock().unwrap();
    let quiet = table.quiet_places(key);
    if !relay.usage.lock().unwrap().has_room_freeing(key, quiet, limits) {
        return None;
    }
    let mut ended = Vec::new();
    let slot = loop {
        if let Some(slot) = KeySlot::take(&relay.usage, key, limits) {
            break Some(slot);
        }
        let Some(gone) = table.end_longest_quiet(key) else { break None };
        relay.counted.quiet_ended_for_key();
        ended.extend(gone);
    };
    drop(table);
    tell(ended);
    slot
}
