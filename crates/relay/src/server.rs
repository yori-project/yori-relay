//! The relay itself: it takes connections over QUIC and
//! over TLS on TCP, has each prove a device key, and passes packets
//! between them on the dials they make, by key. It reads nothing of what
//! it passes, keeps nothing once a connection is gone, and logs counts
//! only.

mod accept;
mod addresses;
mod admission;
mod bucket;
mod counts;
mod fair_pool;
mod files;
mod identity;
mod limits;
mod range;
mod reread;
mod serve;
mod socket;
mod table;
mod upgrade;
mod usage;

pub use counts::Counts;
pub use identity::Identity;
pub use limits::range::RangeLimits;
pub use limits::relay::RelayLimits;
pub use limits::{KeyLimits, Limits};

use admission::{Admission, AdmissionSlot, Ended, Limit, Refusal};
use anyhow::Result;
use counts::Counted;
use identity::{CertificateFiles, Showing};
use limits::LimitsFile;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use table::{ConnectionId, Table};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use usage::Usage;
use yori_relay_protocol::frame::SILENT_FOR;
use yori_relay_protocol::pin::Pin;

/// Where a relay's log lines go.
pub type Log = Arc<dyn Fn(String) + Send + Sync>;

/// What a relay is started with.
pub struct Settings {
    /// Where it listens for QUIC.
    pub udp: SocketAddr,
    /// Where it listens for TLS over TCP: the same port number, since a
    /// machine knows a relay by one port. Port 0 is the port `udp` got.
    pub tcp: SocketAddr,
    pub identity: Identity,
    /// Its limits file. Without one nothing is limited but the relay's
    /// own use and a range of addresses'.
    pub limits: Option<PathBuf>,
    pub timers: Timers,
    pub log: Log,
}

/// A relay's times.
#[derive(Clone, Copy, Debug)]
pub struct Timers {
    /// How long a new connection has to finish its handshake and prove
    /// a key.
    pub proved_within: Duration,
    /// How long a listener has to accept a dial before the dialer is
    /// told it got no answer.
    pub accepted_within: Duration,
    /// How long a connection may say nothing before it is given up.
    pub silent_for: Duration,
    /// How long a place whose holder went quiet (silent, or its transport
    /// failed) is kept for its machine to take over, from when that
    /// holder was last heard (`--place-grace`).
    pub place_grace: Duration,
    /// How long a connection turned away over TCP has for its TLS and
    /// its request before it is closed as it stands: a few round trips on
    /// a slow path, and far less than one taken has to prove a key.
    pub refused_within: Duration,
    /// How often the limits file is looked at.
    pub reread_every: Duration,
    /// How often the counts are logged, when they changed.
    pub count_every: Duration,
}

impl Default for Timers {
    fn default() -> Self {
        Timers {
            proved_within: Duration::from_secs(10),
            accepted_within: Duration::from_secs(10),
            silent_for: SILENT_FOR,
            place_grace: Duration::from_secs(90),
            refused_within: Duration::from_secs(3),
            reread_every: Duration::from_secs(2),
            count_every: Duration::from_secs(60),
        }
    }
}

/// What every connection's task shares.
struct Shared {
    table: Mutex<Table>,
    usage: Arc<Mutex<Usage>>,
    admission: Arc<Mutex<Admission>>,
    limits: watch::Receiver<Limits>,
    showing: Arc<Showing>,
    counted: Counted,
    /// The counts the log said last, all none until it first says them:
    /// the next line says what changed since.
    said: Mutex<Counts>,
    timers: Timers,
    connections_made: AtomicU64,
}

impl Shared {
    fn next_connection(&self) -> ConnectionId {
        ConnectionId(self.connections_made.fetch_add(1, Ordering::Relaxed))
    }

    /// A new connection from `address`, if it passes every limit
    /// ([`admission`]): its slot, and what resolves if it is ended to make
    /// room for another. If not, the limit that turned it away, counted.
    fn arrive(&self, address: SocketAddr) -> Result<(serve::Arriving, Ended), Limit> {
        let limits = *self.limits.borrow();
        match AdmissionSlot::take(&self.admission, address.ip(), &limits) {
            Ok((slot, ended)) => Ok((serve::Arriving { address, slot }, ended)),
            Err(limit) => {
                self.counted.turned_away(limit);
                Err(limit)
            }
        }
    }

    /// [`Shared::arrive`], for a connection that is told why if it is
    /// turned away: the limit that turned it away, and a slot to tell it
    /// if its range may be told one more now and the relay's rate has room
    /// for the handshake telling is, decided under the same lock.
    fn arrive_or_tell(&self, address: SocketAddr) -> Result<(serve::Arriving, Ended), Refusal> {
        let limits = *self.limits.borrow();
        match AdmissionSlot::take_or_tell(&self.admission, address.ip(), &limits) {
            Ok((slot, ended)) => Ok((serve::Arriving { address, slot }, ended)),
            Err(refusal) => {
                self.counted.turned_away(refusal.limit);
                Err(refusal)
            }
        }
    }

    fn counts(&self) -> Counts {
        let sizes = self.table.lock().unwrap().sizes();
        let admitted = self.admission.lock().unwrap().counts();
        self.counted.with(sizes, admitted)
    }

    /// Log the counts, if they changed since they were last said.
    fn say_counts(&self, log: &Log) {
        let counts = self.counts();
        let mut said = self.said.lock().unwrap();
        if counts != *said {
            log(counts.line(&said));
            *said = counts;
        }
    }
}

/// How a relay's stop ended ([`Relay::stop`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    /// Every connection was told, and has drained.
    EveryConnectionTold,
    /// The time given passed first: some may not have heard.
    OutOfTime,
}

/// Where a relay's counts are read, beside the relay: its counts socket
/// asks it.
#[derive(Clone)]
pub struct Counter(Arc<Shared>);

impl Counter {
    /// The relay's counts, taken now.
    pub fn counts(&self) -> Counts {
        self.0.counts()
    }
}

/// A running relay. Dropping it stops it, and ends its connections.
pub struct Relay {
    shared: Arc<Shared>,
    udp: SocketAddr,
    tcp: SocketAddr,
    endpoint: quinn::Endpoint,
    tasks: Vec<JoinHandle<()>>,
    log: Log,
}

impl Relay {
    /// Start a relay: bind both addresses, read the limits file, and
    /// take connections from then on, reading the limits file and the
    /// certificate files again when they change.
    pub async fn start(settings: Settings) -> Result<Relay> {
        let Settings { udp, tcp, identity, limits, timers, log } = settings;
        let (loaded, certificate_files) = identity.into_parts();
        let showing = Showing::new(loaded)?;
        let (socket, listener) = accept::listen(udp, tcp).await?;
        let endpoint = accept::quic_endpoint(socket, showing.now().quic.clone())?;
        let (udp, tcp) = (canonical(endpoint.local_addr()?), canonical(listener.local_addr()?));
        let (limits_file, read) = match limits {
            Some(path) => {
                let (text, read) = limits::read(&path).await?;
                (Some((path, text)), read)
            }
            None => (None, Limits::default()),
        };
        let (in_force, limits) = watch::channel(read);
        let shared = Arc::new(Shared {
            table: Mutex::new(Table::new(timers.place_grace)),
            usage: Arc::default(),
            admission: Arc::default(),
            limits,
            showing: showing.clone(),
            counted: Counted::default(),
            said: Mutex::default(),
            timers,
            connections_made: AtomicU64::new(0),
        });
        let mut tasks = vec![
            tokio::spawn(accept::quic(endpoint.clone(), shared.clone())),
            tokio::spawn(accept::tcp(listener, shared.clone())),
            tokio::spawn(tidy_and_count(shared.clone(), log.clone())),
            tokio::spawn(sweep_addresses(shared.clone())),
        ];
        let every = timers.reread_every;
        if let Some((path, text)) = limits_file {
            let watched = LimitsFile { path, limits: in_force };
            tasks.push(tokio::spawn(reread::reread(watched, text, every, log.clone())));
        }
        if let Some((files, read)) = certificate_files {
            let watched = CertificateFiles { files, showing, endpoint: endpoint.clone() };
            tasks.push(tokio::spawn(reread::reread(watched, read, every, log.clone())));
        }
        Ok(Relay { shared, udp, tcp, endpoint, tasks, log })
    }

    /// Where it listens for QUIC (the port the OS picked, for port 0).
    pub fn udp_addr(&self) -> SocketAddr {
        self.udp
    }

    /// Where it listens for TLS over TCP.
    pub fn tcp_addr(&self) -> SocketAddr {
        self.tcp
    }

    /// The pin of the key it shows now.
    pub fn pin(&self) -> Pin {
        self.shared.showing.pin()
    }

    /// Its counts so far.
    pub fn counts(&self) -> Counts {
        self.shared.counts()
    }

    /// Where its log lines go.
    pub fn log(&self) -> Log {
        self.log.clone()
    }

    /// Where its counts are read from beside it, for as long as it runs.
    pub fn counter(&self) -> Counter {
        Counter(self.shared.clone())
    }

    /// The limits in force now.
    pub fn limits(&self) -> Limits {
        *self.shared.limits.borrow()
    }

    /// Stop, telling every connection:
    /// say the counts if they changed since they were last said, end every
    /// connection as dropping the relay does, then wait until each has
    /// drained, at most `within`.
    pub async fn stop(self, within: Duration) -> Stopped {
        self.shared.say_counts(&self.log);
        self.close();
        match tokio::time::timeout(within, self.endpoint.wait_idle()).await {
            Ok(()) => Stopped::EveryConnectionTold,
            Err(_) => Stopped::OutOfTime,
        }
    }

    /// End every task, which ends every connection's (each TCP connection
    /// closes), and close the QUIC endpoint, which tells every QUIC
    /// connection at once. Again is harmless.
    fn close(&self) {
        for task in &self.tasks {
            task.abort();
        }
        self.endpoint.close(quinn::VarInt::from_u32(0), b"");
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.close();
    }
}

/// Every [`Timers::count_every`]: forget the keys that use nothing any
/// more, and log the counts if they changed.
async fn tidy_and_count(shared: Arc<Shared>, log: Log) {
    let mut tick = tokio::time::interval(shared.timers.count_every);
    tick.tick().await;
    loop {
        tick.tick().await;
        let limits = *shared.limits.borrow();
        shared.usage.lock().unwrap().forget_unused_keys(&limits.key, Instant::now());
        shared.say_counts(&log);
    }
}

/// How often the relay forgets the ranges it remembers that are due to be
/// forgotten (those that hold nothing and whose rates are owed nothing),
/// under the admission's lock, never the one relayed packets take.
const SWEEP_EVERY: Duration = Duration::from_millis(100);

/// Every [`SWEEP_EVERY`]: forget the next ranges that use nothing any
/// more.
async fn sweep_addresses(shared: Arc<Shared>) {
    let mut tick = tokio::time::interval(SWEEP_EVERY);
    loop {
        tick.tick().await;
        let limits = *shared.limits.borrow();
        shared.admission.lock().unwrap().sweep(&limits, Instant::now(), SWEEP_EVERY);
    }
}

/// An IPv4 address mapped into IPv6 (`::ffff:192.0.2.1`), as IPv4: one
/// machine is one address however it arrived.
fn canonical(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}
