//! Who listens and the dials between connections, with no network: each
//! change, and what it says to tell whom.

use super::*;
use crate::by_hand::signer::TestSigner;
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use yori_relay_protocol::frame::{MAX_PLACE_DIALS, PLACE_DIALS, PlaceDial, ToRelay};
use yori_relay_protocol::link::{self, Link, Received};
use yori_relay_protocol::major::Major;
use yori_relay_protocol::proof::{EXPORTED, Exported};
use yori_relay_protocol::take_over::Claim;

/// How long a place whose holder went quiet is kept.
const GRACE: Duration = Duration::from_secs(90);

const NO_LIMITS: KeyLimits = KeyLimits { bytes_per_second: None, burst_bytes: None, machines: None, connections: None };

/// A table with one connection for each of `keys`, numbered from 0.
fn table(keys: &[Key]) -> Table {
    let mut table = Table::new(GRACE);
    let usage = Arc::default();
    for (number, key) in keys.iter().enumerate() {
        let slot = KeySlot::take(&usage, *key, &NO_LIMITS).unwrap();
        table.add(ConnectionId(number as u64), *key, slot, holder().0, Instant::now());
    }
    table
}

/// A transport connection to hold a place, and what it is told on.
fn holder() -> (Holder, Link<ToRelay, FromRelay>) {
    let (here, there) = tokio::io::duplex(1 << 16);
    let ((read, write), (their_read, their_write)) = (tokio::io::split(here), tokio::io::split(there));
    let link: Link<FromRelay, ToRelay> = link::over(read, write, None, Major::One);
    let secret = Secret::new().unwrap();
    let capabilities = Capabilities::default();
    let holder = Holder { sender: link.sender, secret, ending: Ending::default(), admission: 0, capabilities };
    // The link's own reading half is never read: the far end reads what
    // it is told.
    std::mem::forget(link.receiver);
    (holder, link::over(their_read, their_write, None, Major::One))
}

/// `id` listens for its key, ending no quiet place to.
fn listen(table: &mut Table, id: ConnectionId) -> Result<(), ListenRefused> {
    table.listen(id).map(|ended| assert!(ended.is_none(), "a quiet place ended"))
}

/// The connection `id` is over.
fn remove(table: &mut Table, id: ConnectionId) -> Vec<Telling> {
    let ending = table.connections[&id].holder.ending.clone();
    table.remove(id, &ending)
}

/// How many connections, listeners and dials there are.
fn sizes(table: &Table) -> (usize, usize, usize) {
    let sizes = table.sizes();
    (sizes.connections, sizes.listening, sizes.dials)
}

fn key() -> Key {
    yori_relay_protocol::key::Signer::key(&TestSigner::generate())
}

fn from() -> SocketAddr {
    "192.0.2.9:4000".parse().unwrap()
}

fn asked(ask: u32, to: Key) -> Asked {
    Asked { ask, to, from: from() }
}

const A: ConnectionId = ConnectionId(0);
const B: ConnectionId = ConnectionId(1);
const C: ConnectionId = ConnectionId(2);

/// `id` dials `to` and the listener accepts: the dial at each end.
fn open(table: &mut Table, id: ConnectionId, listener: ConnectionId, to: Key) -> (DialId, DialId) {
    let (_, arrived) = table.dial(id, asked(7, to), &NO_LIMITS, Instant::now()).unwrap();
    let FromRelay::Arrived { dial: there, address } = arrived else { panic!("{arrived:?}") };
    assert_eq!(address, from());
    let (_, dialed) = table.accept(listener, there).unwrap();
    let FromRelay::Dialed { ask: 7, dial: here } = dialed else { panic!("{dialed:?}") };
    (here, there)
}

#[tokio::test]
async fn one_connection_listens_for_a_key_until_it_is_gone() {
    let shared = key();
    let mut table = table(&[shared, shared, key()]);
    assert_eq!(listen(&mut table, A), Ok(()));
    assert_eq!(listen(&mut table, A), Ok(()), "asking twice changes nothing");
    assert_eq!(listen(&mut table, B), Err(ListenRefused::AlreadyListening));
    assert_eq!(listen(&mut table, C), Ok(()), "another key is another place");
    remove(&mut table, A);
    assert_eq!(listen(&mut table, B), Ok(()));
}

#[tokio::test]
async fn a_packet_passes_only_on_an_open_dial_between_its_two_ends() {
    let keys = [key(), key(), key()];
    let mut table = table(&keys);
    listen(&mut table, B).unwrap();
    assert_eq!(table.dial(A, asked(1, keys[2]), &NO_LIMITS, Instant::now()).err(), Some(DialRefused::NobodyListening));

    let (_, arrived) = table.dial(A, asked(1, keys[1]), &NO_LIMITS, Instant::now()).unwrap();
    let FromRelay::Arrived { dial: there, .. } = arrived else { panic!("{arrived:?}") };
    let here = DialId(0);
    assert!(table.far(A, here).is_none() && table.far(B, there).is_none(), "not accepted yet");
    assert!(table.accept(A, here).is_none(), "only the listener accepts");
    assert!(table.accept(C, there).is_none(), "and only its own dial");
    assert!(table.accept(B, there).is_some());
    assert!(table.accept(B, there).is_none(), "once");
    assert_eq!(table.far(A, here).map(|(_, dial)| dial), Some(there));
    assert_eq!(table.far(B, there).map(|(_, dial)| dial), Some(here));
    // The third connection is an end of nothing.
    assert!(table.far(C, here).is_none() && table.far(C, there).is_none());
    assert_eq!(sizes(&table), (3, 1, 1));
}

#[tokio::test]
async fn a_dial_ends_at_both_ends_when_either_hangs_up_or_goes() {
    let keys = [key(), key(), key()];
    let mut table = table(&keys);
    listen(&mut table, B).unwrap();
    let (here, there) = open(&mut table, A, B, keys[1]);
    let (_, told) = table.hang_up(A, here).unwrap();
    assert_eq!(told, FromRelay::Ended { dial: there });
    assert!(table.far(B, there).is_none() && table.hang_up(B, there).is_none());

    // The listener goes: an open dial is ended, one still asked for wasn't made.
    let (here, _) = open(&mut table, A, B, keys[1]);
    table.dial(C, asked(9, keys[1]), &NO_LIMITS, Instant::now()).unwrap();
    let mut told: Vec<FromRelay> = remove(&mut table, B).into_iter().map(|(_, frame)| frame).collect();
    told.sort_by_key(|frame| matches!(frame, FromRelay::Ended { .. }));
    let not_dialed = FromRelay::NotDialed { ask: 9, why: DialRefused::NobodyListening };
    assert_eq!(told, [not_dialed, FromRelay::Ended { dial: here }]);
    assert_eq!(sizes(&table), (2, 0, 0));
}

#[tokio::test]
async fn a_connection_dials_a_key_once_and_a_key_only_as_many_machines_as_it_may() {
    let dialer = key();
    let keys = [dialer, dialer, key(), key()];
    let mut table = table(&keys);
    let (first, second) = (ConnectionId(2), ConnectionId(3));
    table.listen(first).unwrap();
    table.listen(second).unwrap();
    let one = KeyLimits { machines: NonZeroU32::new(1), ..NO_LIMITS };
    table.dial(A, asked(1, keys[2]), &one, Instant::now()).unwrap();
    assert_eq!(table.dial(A, asked(2, keys[2]), &one, Instant::now()).err(), Some(DialRefused::AlreadyDialed));
    assert_eq!(table.dial(A, asked(3, keys[3]), &one, Instant::now()).err(), Some(DialRefused::TooManyMachines));
    // The key's other connection counts with it: the same machine again, never a second.
    assert_eq!(table.dial(B, asked(4, keys[3]), &one, Instant::now()).err(), Some(DialRefused::TooManyMachines));
    assert!(table.dial(B, asked(5, keys[2]), &one, Instant::now()).is_ok());
    assert!(table.dial(B, asked(6, keys[3]), &NO_LIMITS, Instant::now()).is_ok());
}

#[tokio::test]
async fn a_connection_may_dial_the_key_it_listens_for() {
    let own = key();
    let mut table = table(&[own]);
    listen(&mut table, A).unwrap();
    let (here, there) = open(&mut table, A, A, own);
    assert_ne!(here, there);
    assert_eq!(table.far(A, here).map(|(_, dial)| dial), Some(there));
    assert_eq!(table.far(A, there).map(|(_, dial)| dial), Some(here));
    assert!(remove(&mut table, A).is_empty());
}

#[tokio::test]
async fn a_dial_not_yet_accepted_is_taken_back_by_what_it_was_asked_with() {
    let keys = [key(), key()];
    let mut table = table(&keys);
    listen(&mut table, B).unwrap();
    let (_, arrived) = table.dial(A, asked(3, keys[1]), &NO_LIMITS, Instant::now()).unwrap();
    let FromRelay::Arrived { dial: there, .. } = arrived else { panic!("{arrived:?}") };
    assert!(table.take_back(A, 4).is_none(), "another ask is another dial");
    assert!(table.take_back(B, 3).is_none(), "only the one that asked takes it back");
    let (_, told) = table.take_back(A, 3).unwrap();
    assert_eq!(told, FromRelay::Ended { dial: there });
    assert!(table.accept(B, there).is_none() && table.take_back(A, 3).is_none());
    assert_eq!(sizes(&table), (2, 1, 0));
    // The key may be dialed again; an open dial is never taken back.
    let (here, _) = open(&mut table, A, B, keys[1]);
    assert!(table.take_back(A, 7).is_none());
    assert!(table.far(A, here).is_some());
}

#[tokio::test]
async fn a_listener_is_told_of_only_so_many_dials_it_hasnt_accepted() {
    let listener = key();
    let dialers: Vec<Key> = (0..=MAX_UNACCEPTED).map(|_| key()).collect();
    let mut table = table(&[&[listener][..], &dialers[..]].concat());
    listen(&mut table, A).unwrap();
    let mut arrived = Vec::new();
    for dialer in 1..=MAX_UNACCEPTED as u64 {
        let (_, told) = table.dial(ConnectionId(dialer), asked(0, listener), &NO_LIMITS, Instant::now()).unwrap();
        let FromRelay::Arrived { dial, .. } = told else { panic!("{told:?}") };
        arrived.push(dial);
    }
    let one_more = ConnectionId(MAX_UNACCEPTED as u64 + 1);
    assert_eq!(
        table.dial(one_more, asked(0, listener), &NO_LIMITS, Instant::now()).err(),
        Some(DialRefused::ListenerBusy)
    );
    // One accepted, there is room for one more.
    table.accept(A, arrived[0]).unwrap();
    assert!(table.dial(one_more, asked(0, listener), &NO_LIMITS, Instant::now()).is_ok());
}

/// What `told` brings next, a frame.
async fn next(told: &mut Link<ToRelay, FromRelay>) -> FromRelay {
    let received = tokio::time::timeout(std::time::Duration::from_secs(5), told.receiver.next()).await;
    match received.expect("nothing was said") {
        Ok(Received::Control(frame)) => frame,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_place_taken_over_keeps_its_listening_and_dials_and_its_old_holder_is_done() {
    let keys = [key(), key(), key()];
    let mut table = table(&keys);
    listen(&mut table, B).unwrap();
    let (here, there) = open(&mut table, A, B, keys[1]);
    let old = table.connections[&B].holder.ending.clone();
    let (holder, mut told) = holder();
    let secret = table.connections[&B].holder.secret;
    table.hand_over(B, holder, 1, secret);
    // The old holder is told it is done, and its end leaves the place as it is.
    tokio::time::timeout(std::time::Duration::from_secs(5), old.notified()).await.expect("never told it is done");
    assert!(table.remove(B, &old).is_empty());
    assert_eq!(sizes(&table), (3, 1, 1));
    assert_eq!(listen(&mut table, C), Ok(()), "another key, another place");
    // Packets pass on the same numbers, and reach the new holder.
    let (sender, dial) = table.far(A, here).unwrap();
    assert_eq!(dial, there);
    sender.control(FromRelay::Limiting);
    assert_eq!(next(&mut told).await, FromRelay::Limiting);
    assert_eq!(table.far(B, there).map(|(_, dial)| dial), Some(here));
    // A dial that arrives now is told to the new holder.
    let (sender, arrived) = table.dial(C, asked(4, keys[1]), &NO_LIMITS, Instant::now()).unwrap();
    sender.control(arrived);
    assert!(matches!(next(&mut told).await, FromRelay::Arrived { .. }));
}

#[tokio::test]
async fn a_place_taken_over_is_told_its_dials_as_they_are_and_none_is_taken_back() {
    let keys = [key(), key(), key()];
    let mut table = table(&keys);
    listen(&mut table, B).unwrap();
    listen(&mut table, C).unwrap();
    // B was told of a dial it hasn't accepted, asked for one C hasn't, and
    // has one open with C.
    let (_, arrived) = table.dial(A, asked(1, keys[1]), &NO_LIMITS, Instant::now()).unwrap();
    let FromRelay::Arrived { dial: unaccepted, .. } = arrived else { panic!("{arrived:?}") };
    let (_, arrived) = table.dial(B, asked(2, keys[2]), &NO_LIMITS, Instant::now()).unwrap();
    let FromRelay::Arrived { dial: unopened_there, .. } = arrived else { panic!("{arrived:?}") };
    let (holder, _told) = holder();
    let secret = table.connections[&B].holder.secret;
    table.hand_over(B, holder, 1, secret);

    let said = table.place_of(B, Major::One);
    let [FromRelay::Place { listening: true, dials, more: false }] = said.as_slice() else { panic!("{said:?}") };
    let unopened_here = table.connections[&B].asked(2).unwrap();
    let expected = [
        PlaceDial::Arrived { dial: unaccepted, address: from(), open: false },
        PlaceDial::Asked { ask: 2, dial: unopened_here, open: false },
    ];
    assert_eq!(dials.len(), expected.len(), "{dials:?}");
    assert!(expected.iter().all(|dial| dials.contains(dial)), "{dials:?}");
    // Both are as they were: the one told of may be accepted, and the one
    // asked for still is when its listener accepts.
    assert!(table.accept(B, unaccepted).is_some());
    assert!(matches!(table.accept(C, unopened_there), Some((_, FromRelay::Dialed { ask: 2, .. }))));
}

#[tokio::test]
async fn a_place_with_more_dials_than_a_frame_names_is_told_them_in_frames_that_say_more() {
    let keys: Vec<Key> = (0..2 * PLACE_DIALS + 2).map(|_| key()).collect();
    let mut table = table(&keys);
    listen(&mut table, A).unwrap();
    for (n, dialer) in (1..keys.len()).map(|n| ConnectionId(n as u64)).enumerate() {
        let (_, arrived) = table.dial(dialer, asked(n as u32, keys[0]), &NO_LIMITS, Instant::now()).unwrap();
        let FromRelay::Arrived { dial, .. } = arrived else { panic!("{arrived:?}") };
        table.accept(A, dial).unwrap();
    }
    let said = table.place_of(A, Major::Legacy);
    let more: Vec<bool> = said.iter().map(|frame| matches!(frame, FromRelay::Place { more: true, .. })).collect();
    assert_eq!(more, [true, true, false], "{said:?}");
    let named: usize = said
        .iter()
        .map(|frame| match frame {
            FromRelay::Place { dials, .. } => dials.len(),
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(named, keys.len() - 1);
}

#[tokio::test]
async fn only_a_connection_of_the_key_proved_whose_secret_is_proved_is_taken_over() {
    let keys = [key(), key()];
    let mut table = table(&keys);
    let exported = Exported::new([3u8; EXPORTED]);
    let secret = table.connections[&A].holder.secret;
    let claim = secret.claim(1, &exported);
    assert_eq!(table.taken_over(keys[0], &claim, &exported, Instant::now()), Some((A, secret)));
    assert_eq!(table.taken_over(keys[1], &claim, &exported, Instant::now()), None, "another key");
    assert_eq!(
        table.taken_over(keys[0], &claim, &Exported::new([4u8; EXPORTED]), Instant::now()),
        None,
        "another session"
    );
    let another = Secret::new().unwrap().claim(1, &exported);
    assert_eq!(table.taken_over(keys[0], &another, &exported, Instant::now()), None, "another secret");
    // Once taken over, the secret the take-over proved takes the place
    // too, as the new one does, but only for a later number.
    let (holder, _told) = holder();
    let given = holder.secret;
    table.hand_over(A, holder, 1, secret);
    assert_eq!(
        table.taken_over(keys[0], &claim, &exported, Instant::now()),
        None,
        "a number not after the one that holds it"
    );
    assert_eq!(table.taken_over(keys[0], &secret.claim(2, &exported), &exported, Instant::now()), Some((A, secret)));
    assert_eq!(table.taken_over(keys[0], &given.claim(2, &exported), &exported, Instant::now()), Some((A, given)));
    // Said by a connection that doesn't hold the place, holding its secret
    // changes nothing; said by the holder, the secret before takes it no
    // more.
    table.holds_secret(A, &Ending::default());
    assert_eq!(table.taken_over(keys[0], &secret.claim(2, &exported), &exported, Instant::now()), Some((A, secret)));
    let holding = table.connections[&A].holder.ending.clone();
    table.holds_secret(A, &holding);
    assert_eq!(
        table.taken_over(keys[0], &secret.claim(2, &exported), &exported, Instant::now()),
        None,
        "the secret before"
    );
    assert_eq!(table.taken_over(keys[0], &given.claim(2, &exported), &exported, Instant::now()), Some((A, given)));
    remove(&mut table, A);
    let fresh = Secret::new().unwrap();
    assert_eq!(
        table.taken_over(keys[0], &fresh.claim(2, &exported), &exported, Instant::now()),
        None,
        "a place that is gone"
    );
}

#[tokio::test]
async fn a_take_over_takes_only_the_place_its_claim_names() {
    // Two places of one key.
    let one = key();
    let keys = [one, one];
    let table = table(&keys);
    let exported = Exported::new([3u8; EXPORTED]);
    let (a, b) = (table.connections[&A].holder.secret, table.connections[&B].holder.secret);
    assert_eq!(table.taken_over(keys[0], &a.claim(1, &exported), &exported, Instant::now()), Some((A, a)));
    assert_eq!(table.taken_over(keys[0], &b.claim(1, &exported), &exported, Instant::now()), Some((B, b)));
    // A's proof, naming B's place.
    let misnamed = Claim { place: b.place(), ..a.claim(1, &exported) };
    assert_eq!(table.taken_over(keys[0], &misnamed, &exported, Instant::now()), None);

    // Each secret that takes a place over names it, and none that doesn't.
    let mut table = table;
    assert_eq!(table.by_place.len(), 2);
    let (holder, _told) = holder();
    let given = holder.secret;
    table.hand_over(A, holder, 1, a);
    assert_eq!(table.by_place.len(), 3, "the secret before and the one given");
    let holding = table.connections[&A].holder.ending.clone();
    table.holds_secret(A, &holding);
    assert_eq!(table.by_place.get(&a.place()), None);
    assert_eq!(table.by_place.get(&given.place()), Some(&A));
    remove(&mut table, A);
    assert_eq!(table.by_place.len(), 1);
}

#[tokio::test]
async fn a_place_has_no_more_dials_than_a_place_may_have_made_or_arrived() {
    let keys: Vec<Key> = (0..MAX_PLACE_DIALS + 2).map(|_| key()).collect();
    let mut table = table(&keys);
    listen(&mut table, A).unwrap();
    for (n, dialer) in (1..=MAX_PLACE_DIALS).map(|n| ConnectionId(n as u64)).enumerate() {
        let (_, arrived) = table.dial(dialer, asked(n as u32, keys[0]), &NO_LIMITS, Instant::now()).unwrap();
        let FromRelay::Arrived { dial, .. } = arrived else { panic!("{arrived:?}") };
        table.accept(A, dial).unwrap();
    }
    // Past it, no more arrive, and the place makes no more of its own.
    let last = ConnectionId(MAX_PLACE_DIALS as u64 + 1);
    let arrived = table.dial(last, asked(0, keys[0]), &NO_LIMITS, Instant::now());
    assert_eq!(arrived.err(), Some(DialRefused::ListenerBusy));
    table.listen(last).unwrap();
    let made = table.dial(A, asked(9, keys[MAX_PLACE_DIALS + 1]), &NO_LIMITS, Instant::now());
    assert_eq!(made.err(), Some(DialRefused::TooManyDials));
}

#[tokio::test]
async fn a_quiet_holders_place_is_taken_over_within_the_grace_and_refused_after() {
    let key = key();
    let exported = Exported::new([3u8; EXPORTED]);
    let heard = Instant::now();
    for (after, taken) in [(60, true), (89, true), (90, false), (91, false)] {
        let mut table = table(&[key]);
        let (secret, ending) = (table.connections[&A].holder.secret, table.connections[&A].holder.ending.clone());
        assert_eq!(table.holder_gone(A, &ending, heard), Some(heard + GRACE));
        let now = heard + Duration::from_secs(after);
        let took = table.taken_over(key, &secret.claim(1, &exported), &exported, now);
        assert_eq!(took.is_some(), taken, "a take-over {after} s after the holder was last heard");
    }
}

#[tokio::test]
async fn a_transport_connection_that_no_longer_holds_its_place_leaves_nothing_quiet() {
    let key = key();
    let mut table = table(&[key]);
    // Said of a transport connection that doesn't hold it: nothing waits.
    assert_eq!(table.holder_gone(A, &Ending::default(), Instant::now()), None);
    assert_eq!(table.sizes().quiet, 0);
}
