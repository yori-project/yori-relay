//! One connection at a relay, from its handshake to its end. Until it proved a
//! key it is asked for nothing else and gets nothing; after, it may listen for
//! that key, dial others, and pass packets on its open dials, held back while
//! its key is past its limits and never cut for it. One that proves a key may
//! take over the place of a connection of that key from a new network: from
//! then on it holds that place, and the one that held it is done. A holder that
//! goes quiet leaves a quiet place, kept for that take-over; one that says
//! `Leaving`, or that the relay hangs up on, takes its place with it.

use super::Shared;
use super::admission::{AdmissionSlot, Ended, Proof};
use super::identity::Shown;
use super::table::{ConnectionId, Ending, Holder, Table, Telling};
use admit::{Admitted, Place, Proven, admit};
use proved::Proved;
use std::net::SocketAddr;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};
use yori_relay_protocol::frame::{FromRelay, Refused, ToRelay};
use yori_relay_protocol::key::Key;
use yori_relay_protocol::link::{Link, WhyOver};
use yori_relay_protocol::proof::Exported;

/// How often a connection is told its key is being held back.
const LIMITING_SAID_EVERY: Duration = Duration::from_secs(60);

/// What every frame and packet counts as against its key's rate, on top
/// of a packet's own bytes: about what carrying one costs. So a key's
/// requests are bounded as its packets are, and small packets aren't
/// nearly free.
const FRAME_BYTES: usize = 64;

/// A connection that was let in, from the machine at `address`.
pub(super) struct Arriving {
    /// Where the machine is, as this relay sees it.
    pub address: SocketAddr,
    /// Its admission slot, kept while it lasts: through its place's quiet
    /// time too, so a quiet place counts as its holder did.
    pub slot: AdmissionSlot,
}

/// A connection that finished its handshake, over either transport.
pub(super) struct Handshaken {
    pub link: Link<FromRelay, ToRelay>,
    /// What its TLS session exports for the key proof.
    pub exported: Exported,
    /// What its handshake was made with: what its proof must name.
    pub shown: Arc<Shown>,
}

/// Serve a connection whose `handshake` is under way, until it is over.
/// One time covers the handshake and the proof, so a connection that
/// stalls anywhere before it proved a key gives its slot back; and one
/// `ended` to make room for another before it proved one is gone at once.
pub(super) async fn serve(
    relay: Arc<Shared>,
    ended: Ended,
    handshake: impl Future<Output = Option<(Arriving, Handshaken)>>,
) {
    let mut ended = ended;
    let admitting = tokio::time::timeout(relay.timers.proved_within, admit(&relay, handshake));
    let admitted = tokio::select! {
        biased;
        admitted = admitting => admitted,
        () = &mut ended => return,
    };
    let (proven, Arriving { address, slot }) = match admitted {
        Ok(Admitted::Proved(proven, arriving)) => (proven, arriving),
        Ok(Admitted::Refused(link, why, _slot)) => return refuse(*link, why, ended).await,
        // Ended to make room, or turned away while unproved: its slot,
        // given back, is counted so.
        Ok(Admitted::Ended | Admitted::Gone) | Err(_) => return,
    };
    let (Link { sender, mut receiver }, holding) = match join(&relay, *proven, address, &slot) {
        Joined::Holds { link, holding } => (link, holding),
        Joined::Refused(link, why) => return refuse(link, why, ended).await,
    };
    let mut proved = Proved::new(relay.clone(), holding.clone(), sender, address);
    let went = loop {
        let silent = tokio::time::Instant::from_std(proved.heard + relay.timers.silent_for);
        tokio::select! {
            received = receiver.next() => {
                let received = match received {
                    Ok(received) => received,
                    Err(over) => break Went::over(over, proved.heard),
                };
                proved.heard = Instant::now();
                if let ControlFlow::Break(went) = proved.hear(received).await {
                    break went;
                }
            }
            () = tokio::time::sleep_until(silent) => break Went::Quiet { heard: proved.heard },
            () = until(proved.unanswered_at()) => proved.give_up_unanswered(),
            // Another connection of this machine's holds its place now.
            () = holding.ending.notified() => break Went::Done,
        }
    };
    // The table and the slot change before the link is dropped, so a
    // count asked once its machine sees the link end includes them; then
    // nothing more is read from it, and its slot is kept while its place
    // is quiet.
    match let_go(&relay, &holding, went, &slot) {
        Some(kept_until) => {
            drop((receiver, proved));
            wait_out_quiet(&relay, &holding, kept_until, slot, ended).await;
        }
        None => {
            end_place(&relay, &holding, slot);
            drop((receiver, proved));
        }
    }
}

/// How the transport connection holding a place came to be over.
pub(super) enum Went {
    /// It went silent, stopped reading, or its transport failed, last
    /// `heard` then: its machine may have moved, and its place is quiet
    /// until it is taken over.
    Quiet { heard: Instant },
    /// Its place is done with it: its machine said `Leaving`, the relay
    /// hung up on it for what it sent, or another connection holds the
    /// place now.
    Done,
}

impl Went {
    /// How a holder last `heard` then is over, as its link said why.
    fn over(over: WhyOver, heard: Instant) -> Went {
        match over {
            // An end not reading may only have lost its network while
            // others filled its queue: anyone who dials it can, so it
            // keeps its grace as a silent one does.
            WhyOver::Closed | WhyOver::NotReading => Went::Quiet { heard },
            // Bytes only its holder could have sent: no grace for a
            // holder that broke the protocol.
            WhyOver::Unreadable => Went::Done,
        }
    }
}

/// The transport connection holding a place is over, as `went` says: so
/// is the place, with its listening and dials, unless its holder went
/// quiet. Then the place is quiet, and its `slot` counted so, and what is
/// returned is when it is kept until. Otherwise it is to end
/// at once ([`end_place`]). Either way before its holder's link is
/// dropped.
fn let_go(relay: &Shared, holding: &Holding, went: Went, slot: &AdmissionSlot) -> Option<Instant> {
    let Holding { id, ending, .. } = holding;
    let Went::Quiet { heard } = went else { return None };
    let kept_until = relay.table.lock().unwrap().holder_gone(*id, ending, heard)?;
    slot.go_quiet(heard);
    Some(kept_until)
}

/// A quiet place waits for its machine to take it over from wherever it
/// is now, until `kept_until`, the relay's grace after its holder was last
/// heard, or until it is ended for its key's listener coming back, for its
/// key's count, or, its `slot` ended to make room, for the relay being
/// full.
/// Then it ends.
async fn wait_out_quiet(relay: &Shared, holding: &Holding, kept_until: Instant, slot: AdmissionSlot, ended: Ended) {
    tokio::select! {
        () = tokio::time::sleep_until(tokio::time::Instant::from_std(kept_until)) => {}
        () = holding.ending.notified() => {}
        () = ended => {}
    }
    end_place(relay, holding, slot);
}

/// End the place `holding` held, if it still holds it, and give its
/// `slot` back: counted before its dials' far ends are told.
fn end_place(relay: &Shared, holding: &Holding, slot: AdmissionSlot) {
    let gone = relay.table.lock().unwrap().remove(holding.id, &holding.ending);
    drop(slot);
    tell(gone);
}

/// What became of a connection that proved its key.
enum Joined {
    /// It holds a place: what it is served with, and the place.
    Holds { link: Link<FromRelay, ToRelay>, holding: Holding },
    /// It is told why it was refused, then hung up on.
    Refused(Link<FromRelay, ToRelay>, Refused),
}

/// The place a connection holds: its number, the key proved for it, and
/// what tells the connection another took the place over.
#[derive(Clone)]
struct Holding {
    id: ConnectionId,
    key: Key,
    ending: Ending,
}

/// Give a proved connection, whose admission slot is `slot`, its place,
/// and tell it it is proved. One that takes another's place over is
/// refused when that place isn't there, or isn't its key's, or when it
/// takes it from a range with no room even in that place's stead.
fn join(relay: &Shared, proven: Proven, address: SocketAddr, slot: &AdmissionSlot) -> Joined {
    let Proven { link, key, exported, place, secret, capabilities } = proven;
    let ending = Ending::default();
    let sender = link.sender.clone();
    let holder = Holder { sender, secret, ending: ending.clone(), admission: slot.entry(), capabilities };
    let proved = FromRelay::Proved { address, secret, keeps_place: keeps_place(relay.timers.place_grace) };
    let id = match place {
        Place::Own(slot) => {
            let id = relay.next_connection();
            relay.table.lock().unwrap().add(id, key, slot, holder, Instant::now());
            link.sender.control(proved);
            id
        }
        Place::TakenOver { claim, counted } => {
            let mut table = relay.table.lock().unwrap();
            let taken = table.taken_over(key, &claim, &exported, Instant::now());
            let Some((id, secret_proved)) = taken.filter(|(id, _)| counted || in_place_of(relay, &table, *id, slot))
            else {
                return Joined::Refused(link, not_taken_over(relay, counted));
            };
            relay.counted.taken_over();
            table.hand_over(id, holder, claim.number, secret_proved);
            // Said once the place is this connection's, and before anything
            // else is said to it: what the table tells it waits for the
            // table, and what its dials bring it comes after (or, in
            // datagrams, ahead, which a machine takes as the place's). So
            // what the place has is said as it is now, and anything after
            // is said after it.
            link.sender.control(proved);
            for frame in table.place_of(id, link.sender.major()) {
                link.sender.control(frame);
            }
            id
        }
    };
    Joined::Holds { link, holding: Holding { id, key, ending } }
}

/// Whether a connection not yet counted among its ranges' proved, whose
/// slot is `slot`, is counted there taking over `id`'s place, in the stead
/// of the connection that holds it (#243). Under the table's lock, so the
/// place is handed over before anything else can end it.
fn in_place_of(relay: &Shared, table: &Table, id: ConnectionId, slot: &AdmissionSlot) -> bool {
    let limits = *relay.limits.borrow();
    table.holder_admission(id).is_some_and(|old| slot.prove_in_place_of(old, &limits) == Proof::Proved)
}

/// Why a connection that claimed a place isn't let take it over: the
/// place isn't there to take, or, not yet `counted`, its range had no room
/// for it either.
fn not_taken_over(relay: &Shared, counted: bool) -> Refused {
    if !counted {
        return Refused::TooManyFromAddress;
    }
    // Proved, so giving its slot back doesn't count it.
    relay.counted.refused();
    Refused::NotTakenOver
}

/// The grace in whole seconds, as `Proved` says it: as many as it holds.
fn keeps_place(grace: Duration) -> u16 {
    u16::try_from(grace.as_secs()).unwrap_or(u16::MAX)
}

/// Tell a connection whose proof wasn't taken why, and hang up on it once
/// its last word is written; one still unproved is closed at once if it
/// is `ended` to make room meanwhile.
async fn refuse(link: Link<FromRelay, ToRelay>, why: Refused, ended: Ended) {
    let Link { sender, receiver } = link;
    sender.control(FromRelay::Refused(why));
    drop(sender);
    tokio::select! {
        () = receiver.close() => {}
        () = ended => {}
    }
}

/// Tell each connection what became of its dials, in turn after the
/// packets passed to it on the stream before, so a dial's last packets
/// (a listener's closes as it leaves) are never read after its `Ended`.
fn tell(tellings: impl IntoIterator<Item = Telling>) {
    for (sender, frame) in tellings {
        sender.control_after_packets(frame);
    }
}

/// Wait until `at`; for ever, without one.
async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await,
        None => std::future::pending().await,
    }
}

mod admit;
mod proved;
#[cfg(test)]
mod tests;
