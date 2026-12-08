//! A relay's limits: a key past its rate is slowed and
//! never cut; a count past its limit, a key's, an address's or the
//! relay's own, turns the new one away, saying which (QUIC's refusal over
//! UDP, its answer over TCP, a refusal frame at a proof), and leaves what
//! is there, while an office's worth of proved connections from one
//! address all get in; and the numbers are read again when the limits
//! file changes. Small numbers and a handful of packets, but for one
//! office of a hundred: nothing here floods. (What a machine makes of
//! each refusal is that crate's to test.)

use quinn::{ConnectionError, TransportErrorCode};
use std::time::{Duration, Instant};
use yori_relay::by_hand::signer::TestSigner;
use yori_relay::by_hand::test_relay::TestRelay;
use yori_relay::by_hand::waiting::eventually;
use yori_relay::by_hand::{At, ByHand, NotProved, Unopened};
use yori_relay::server::{Limits, Timers};
use yori_relay_protocol::frame::{DialId, DialRefused, FromRelay, Refused};
use yori_relay_protocol::handshake::{quic, tcp};
use yori_relay_protocol::key::Signer as _;
use yori_relay_protocol::upgrade::answer::{NotSwitched, TurnedAway};

/// A relay that looks at its limits file often.
async fn relay_with(limits: &str) -> TestRelay {
    let timers = Timers { reread_every: Duration::from_millis(50), ..Timers::default() };
    TestRelay::with(Some(limits), timers).await
}

/// A listener of a new key's at `relay`, and its key.
async fn listener(relay: &TestRelay) -> (ByHand, TestSigner) {
    let key = TestSigner::generate();
    let mut listener = ByHand::proved(&relay.at_over_udp(), &key).await;
    listener.listen().await.unwrap();
    (listener, key)
}

/// A dial from `dialer` to `listener`, whose key is `to`: its number at
/// the dialer and at the listener.
async fn dialed(dialer: &mut ByHand, listener: &mut ByHand, to: &TestSigner) -> (DialId, DialId) {
    dialer.dial(to.key());
    let (arrived, _) = listener.arrived().await;
    (dialer.dialed().await.unwrap(), arrived)
}

/// Whether the relay turned the connection away as `unopened` says: by
/// QUIC's refusal over UDP.
fn refused_over_udp(unopened: &Unopened) -> bool {
    matches!(
        unopened,
        Unopened::Connecting(quic::Connecting::Connection(ConnectionError::ConnectionClosed(close)))
            if close.error_code == TransportErrorCode::CONNECTION_REFUSED
    )
}

/// Why the relay turned the connection away over TCP, as `unopened` says,
/// if it did.
fn turned_away_over_tcp(unopened: &Unopened) -> Option<TurnedAway> {
    match unopened {
        Unopened::Opening(tcp::Opening::Switch(NotSwitched::TurnedAway(why))) => Some(*why),
        _ => None,
    }
}

/// What the relay at `at` says to a new connection it turns away.
async fn turned_away(at: &At) -> Unopened {
    ByHand::open(at).await.err().expect("a connection past the limit was let in")
}

#[tokio::test]
async fn a_key_past_its_rate_is_slowed_never_cut() {
    // A burst of one packet, then four packets a second.
    let relay = relay_with("[key]\nbytes_per_second = 4000\nburst_bytes = 1000\n").await;
    let (mut listener, listener_key) = listener(&relay).await;
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    let (dial, arrived) = dialed(&mut dialer, &mut listener, &listener_key).await;

    let started = Instant::now();
    for number in 0..4u8 {
        assert!(dialer.send(dial, &[number; 1000]));
    }
    // Every packet arrives, in order, the three past the burst no faster
    // than the rate.
    for number in 0..4u8 {
        assert_eq!(listener.packet().await, (arrived, vec![number; 1000]));
    }
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(700), "3000 bytes past the burst at 4000 a second took {took:?}");
    let counts = relay.relay.counts();
    assert!(counts.held >= 3 && counts.dropped == 0 && counts.packets == 4, "{counts:?}");

    // The dialer was told, once, and its connection and dial are as they were.
    assert_eq!(dialer.said().await, Some(FromRelay::Limiting));
    assert!(listener.send(arrived, b"still here"));
    assert_eq!(dialer.packet().await, (dial, b"still here".to_vec()));
    // The listener's own key sent within its burst: it wasn't held.
    assert_eq!(relay.relay.counts().held, counts.held);
}

#[tokio::test]
async fn the_limits_are_read_again_when_the_file_changes() {
    let relay = relay_with("[key]\nbytes_per_second = 2000\nburst_bytes = 1000\n").await;
    let slow = relay.relay.limits();
    assert_eq!(slow.key.bytes_per_second.map(|rate| rate.get()), Some(2000));
    let (mut listener, listener_key) = listener(&relay).await;
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;
    let (dial, arrived) = dialed(&mut dialer, &mut listener, &listener_key).await;
    for number in 0..2u8 {
        assert!(dialer.send(dial, &[number; 1000]));
    }
    for number in 0..2u8 {
        assert_eq!(listener.packet().await, (arrived, vec![number; 1000]));
    }
    let held = relay.relay.counts().held;
    assert!(held >= 1, "the second was past the burst");

    // A file that can't be used changes nothing, and the log says so.
    std::fs::write(&relay.limits, "[key]\nbytes_per_second = \"fast\"\n").unwrap();
    let said = eventually(async || {
        let logged = relay.logged();
        logged.iter().any(|line| line.contains("the limits stay as they were")).then_some(()).ok_or(logged)
    });
    said.await.unwrap();
    assert_eq!(relay.relay.limits(), slow);

    // No limits any more: nothing is held from then on.
    std::fs::write(&relay.limits, "").unwrap();
    let unlimited = eventually(async || Some(relay.relay.limits()).filter(|now| *now == Limits::default()).ok_or(()));
    unlimited.await.unwrap();
    for number in 0..8u8 {
        assert!(dialer.send(dial, &[number; 1000]));
    }
    for number in 0..8u8 {
        assert_eq!(listener.packet().await, (arrived, vec![number; 1000]));
    }
    assert_eq!(relay.relay.counts().held, held);
}

#[tokio::test]
async fn many_proved_connections_from_one_address_all_get_in() {
    // People behind one shared address: each connection that proved a key
    // stops counting for the address, so many more than may wait get in.
    let relay = relay_with("[address]\nunproved = 2\n").await;
    let mut machines = Vec::new();
    for _ in 0..8 {
        machines.push(ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await);
    }
    let _over_tcp = ByHand::proved(&relay.at_over_tcp(), &TestSigner::generate()).await;
    assert_eq!(relay.relay.counts().connections, 9);
    assert_eq!(relay.relay.counts().unproved, 0);
}

#[tokio::test]
async fn handshakes_from_one_address_past_its_unproved_are_turned_away_saying_the_relay_is_busy() {
    let timers =
        Timers { reread_every: Duration::from_millis(50), count_every: Duration::from_millis(50), ..Timers::default() };
    let relay = TestRelay::with(Some("[address]\nunproved = 2\n"), timers).await;
    let unproved = [ByHand::unproved(&relay.at_over_udp()).await, ByHand::unproved(&relay.at_over_udp()).await];

    // A third, over UDP and over TCP, is turned away saying the relay is
    // busy: never a broken connection.
    let over_udp = turned_away(&relay.at_over_udp()).await;
    assert!(refused_over_udp(&over_udp), "{}", over_udp.words());
    let over_tcp = turned_away(&relay.at_over_tcp()).await;
    assert_eq!(turned_away_over_tcp(&over_tcp), Some(TurnedAway::Busy), "{}", over_tcp.words());
    // Each turned away once at least.
    let counts = relay.relay.counts();
    assert!(counts.unproved >= 2 && counts.full == 0, "{counts:?}");
    // The log says which limit turned them away, as counts alone.
    let said = eventually(async || {
        let logged = relay.logged();
        let by_limit = |said: &String| {
            counted(said, " with the relay full") == Some(0)
                && counted(said, " with their address's unproved full").is_some_and(|unproved| unproved >= 1)
        };
        logged.iter().any(by_limit).then_some(()).ok_or(logged)
    });
    said.await.unwrap();

    // One proves a key or goes: there is room for another.
    drop(unproved);
    let key = TestSigner::generate();
    let connected = eventually(async || ByHand::try_proved(&relay.at_over_udp(), &key).await.map(|_| ()));
    assert!(connected.await.is_ok(), "never let in");
}

#[tokio::test]
async fn the_relay_takes_only_as_many_connections_as_it_may_whoever_they_are() {
    // Nothing limited by key, room for many unproved, and no fair share
    // kept short of full: the relay's own number still is limited, and a
    // connection that hasn't proved a key yet holds a place in it.
    let relay = relay_with("[relay]\nconnections = 2\nnearly_full_percent = 100\n").await;
    let (mut listener, listener_key) = listener(&relay).await;
    let unproved = ByHand::unproved(&relay.at_over_udp()).await;

    // A third, of another key, is turned away over UDP and over TCP,
    // saying the relay is busy.
    let over_udp = turned_away(&relay.at_over_udp()).await;
    assert!(refused_over_udp(&over_udp), "{}", over_udp.words());
    let over_tcp = turned_away(&relay.at_over_tcp()).await;
    assert_eq!(turned_away_over_tcp(&over_tcp), Some(TurnedAway::Busy), "{}", over_tcp.words());
    let counts = relay.relay.counts();
    assert!(counts.full >= 2 && counts.unproved == 0, "{counts:?}");

    // The unproved one goes: there is room for a machine, and the
    // listener there is as it was.
    drop(unproved);
    let key = TestSigner::generate();
    let connected = eventually(async || ByHand::try_proved(&relay.at_over_udp(), &key).await.map_err(|_| ()));
    let mut dialer = connected.await.expect("never let in");
    dialed(&mut dialer, &mut listener, &listener_key).await;
}

#[tokio::test]
async fn a_key_dials_only_as_many_machines_at_once_as_it_may() {
    let relay = relay_with("[key]\nmachines = 1\n").await;
    let (mut first, first_key) = listener(&relay).await;
    let (mut second, second_key) = listener(&relay).await;
    let mut dialer = ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await;

    let (dial, arrived) = dialed(&mut dialer, &mut first, &first_key).await;
    dialer.dial(second_key.key());
    assert_eq!(dialer.dialed().await, Err(DialRefused::TooManyMachines));
    // The dial it has still passes packets.
    assert!(dialer.send(dial, b"to the first"));
    assert_eq!(first.packet().await, (arrived, b"to the first".to_vec()));
    // Done with the first, it may reach the second.
    dialer.hang_up(dial);
    assert_eq!(first.ended().await, arrived);
    dialed(&mut dialer, &mut second, &second_key).await;
}

#[tokio::test]
async fn one_address_proves_only_so_many_connections_whatever_keys_it_makes() {
    let relay = relay_with("[address]\nproved = 2\n").await;
    let held = [
        ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await,
        ByHand::proved(&relay.at_over_udp(), &TestSigner::generate()).await,
    ];

    // A third, with a key of its own, over UDP and over TCP, is refused
    // at its proof, saying its address has as many as it may.
    for at in [relay.at_over_udp(), relay.at_over_tcp()] {
        let refused = ByHand::try_proved(&at, &TestSigner::generate()).await.err().expect("a third proved");
        assert!(matches!(refused, NotProved::Refused(Refused::TooManyFromAddress)), "not refused at its proof");
    }
    let counts = relay.relay.counts();
    assert!(counts.connections == 2 && counts.refused >= 2, "{counts:?}");

    // One gives its place up and goes: there is room for another. (One
    // that went quiet would keep its slot for the relay's grace.)
    let [one, _other] = held;
    one.leave().await;
    let key = TestSigner::generate();
    let connected = eventually(async || ByHand::try_proved(&relay.at_over_udp(), &key).await.map(|_| ()));
    assert!(connected.await.is_ok(), "never let in");
}

#[tokio::test]
async fn an_office_of_a_hundred_behind_one_address_all_get_in_at_once_with_no_limits_file() {
    // A hundred machines' connections, from one address, each with a key
    // of its own, as many at once as the address may have unproved (16),
    // as fast as it may start them (64 at once, then 32 a second): every
    // one gets in at its first try, and nobody is turned away.
    const OFFICE: usize = 100;
    const AT_ONCE: usize = 16;
    const FIRST_BURST: usize = 64;
    let relay = TestRelay::start().await;
    let mut office = Vec::new();
    while office.len() < OFFICE {
        if office.len() >= FIRST_BURST {
            // Half a second gives the address back 16 new connections.
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
        let keys: Vec<TestSigner> = (0..AT_ONCE.min(OFFICE - office.len())).map(|_| TestSigner::generate()).collect();
        let at = relay.at_over_udp();
        let wave = futures_util::future::join_all(keys.iter().map(|key| ByHand::try_proved(&at, key))).await;
        for connected in wave {
            office.push(connected.ok().expect("a machine of the office was turned away"));
        }
    }
    let counts = relay.relay.counts();
    assert_eq!((counts.connections, counts.refused), (OFFICE as u64, 0), "{counts:?}");
}

#[tokio::test]
async fn new_connections_from_one_address_past_its_rate_are_turned_away_saying_so() {
    let timers =
        Timers { reread_every: Duration::from_millis(50), count_every: Duration::from_millis(50), ..Timers::default() };
    let relay = TestRelay::with(Some("[address]\nhandshakes_per_second = 1\nhandshake_burst = 3\n"), timers).await;
    // Three at once are taken; the next, over UDP and then TCP, is told
    // it comes too fast. (The rate gives one back a second: a slow test
    // machine only takes one or two more first.)
    let mut connected = Vec::new();
    let over_udp = loop {
        assert!(connected.len() < 8, "never turned away");
        match ByHand::open(&relay.at_over_udp()).await {
            Ok(connection) => connected.push(connection),
            Err(unopened) => break unopened,
        }
    };
    assert!(connected.len() >= 3, "{} taken", connected.len());
    assert!(refused_over_udp(&over_udp), "{}", over_udp.words());
    let over_tcp = turned_away(&relay.at_over_tcp()).await;
    assert_eq!(turned_away_over_tcp(&over_tcp), Some(TurnedAway::TooFast), "{}", over_tcp.words());
    let said = eventually(async || {
        let logged = relay.logged();
        let too_fast = |said: &String| counted(said, " with their address too fast").is_some_and(|fast| fast >= 1);
        logged.iter().any(too_fast).then_some(()).ok_or(logged)
    });
    said.await.unwrap();
}

/// How many the relay's log line `said` counts as turned away `for_what`
/// (its words after the number), if it counts them.
fn counted(said: &str, for_what: &str) -> Option<u64> {
    let before = &said[..said.find(for_what)?];
    let number = before.rsplit(|c: char| !c.is_ascii_digit()).next()?;
    number.parse().ok()
}

#[test]
fn a_count_is_read_from_the_words_after_it() {
    let line = "1 connections; 5 turned away (0 with the relay full, 12 with their address's unproved full)";
    assert_eq!(counted(line, " with the relay full"), Some(0));
    assert_eq!(counted(line, " with their address's unproved full"), Some(12));
    assert_eq!(counted(line, " with their address too fast"), None);
}
