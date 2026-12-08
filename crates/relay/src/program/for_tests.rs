//! What a relay a test started does differently: it
//! takes the settings for tests only when a test says it started it, as a
//! daemon does (`yori`'s `settings_for_tests`). The relay reaches nothing
//! of Yori's, so the rule is written again here, with names of its own: a
//! variable set for one program never switches the other's behaviour.
//!
//! The settings are read from the environment into [`ForTests`] before the
//! relay starts, by [`ForTests::read`], a pure function of the variables'
//! values. Under the marker, one that doesn't parse stops the relay
//! ([`Refused`], exit 2): a test given a wrong setting fails at once rather
//! than running with defaults.

use super::NAME;
use crate::server::Timers;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

/// The marker: the pid of the process that started the relay. Without it
/// every other setting is ignored.
pub const STARTED_VAR: &str = "YORI_RELAY_TEST_STARTED";
/// Any of the relay's timers, by field name, in milliseconds:
/// `silent_for=500ms place_grace=300ms`.
pub const TIMERS_VAR: &str = "YORI_RELAY_TEST_TIMERS";
/// An absolute path that doesn't exist: the folder its counts socket is
/// made in.
pub const COUNTS_VAR: &str = "YORI_RELAY_TEST_COUNTS";
/// Where TCP listens instead of `--listen`, whose port is then UDP's
/// alone.
pub const TCP_AT_VAR: &str = "YORI_RELAY_TEST_TCP_AT";

/// The socket the counts are asked on, in the folder [`COUNTS_VAR`] names.
pub const COUNTS_SOCKET: &str = "counts.sock";

/// The settings for tests as the environment has them: each variable's
/// value, when it is set.
#[derive(Clone, Debug, Default)]
pub struct Given {
    pub started: Option<OsString>,
    pub timers: Option<OsString>,
    pub counts: Option<OsString>,
    pub tcp_at: Option<OsString>,
}

impl Given {
    /// As this process's environment has them.
    pub fn from_environment() -> Given {
        Given {
            started: std::env::var_os(STARTED_VAR),
            timers: std::env::var_os(TIMERS_VAR),
            counts: std::env::var_os(COUNTS_VAR),
            tcp_at: std::env::var_os(TCP_AT_VAR),
        }
    }
}

/// What a relay takes of the settings for tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForTests {
    /// A person started it: it takes none, and says it ignored each of
    /// these, which were set.
    Ignored(Vec<&'static str>),
    /// A test started it, and it takes these.
    Taken(Taken),
}

/// The settings for tests a relay a test started takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The pid of the process that started it: once its parent is no
    /// longer this one, it stops.
    pub starter: u32,
    pub timers: Vec<TimerSet>,
    /// The folder its counts socket is made in.
    pub counts: Option<PathBuf>,
    /// Where TCP listens instead of `--listen`.
    pub tcp_at: Option<SocketAddr>,
}

/// One of the relay's timers, set for a test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimerSet {
    pub timer: Timer,
    pub to: Duration,
}

/// A timer of the relay's a test may set: each a field of [`Timers`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    ProvedWithin,
    AcceptedWithin,
    SilentFor,
    PlaceGrace,
    RefusedWithin,
    RereadEvery,
    CountEvery,
}

/// A setting for tests a relay a test started can't take: which, as it was
/// given, and why.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    pub var: &'static str,
    pub value: String,
    pub why: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {:?} isn't a setting for tests it takes: {}", self.var, self.value, self.why)
    }
}

impl std::error::Error for Refused {}

impl ForTests {
    /// What a relay takes of `given`: all of it when the marker is set,
    /// else none.
    pub fn read(given: Given) -> Result<ForTests, Refused> {
        let Given { started, timers, counts, tcp_at } = given;
        let Some(started) = started else {
            let set = [(TIMERS_VAR, &timers), (COUNTS_VAR, &counts), (TCP_AT_VAR, &tcp_at)];
            let ignored = set.into_iter().filter(|(_, value)| value.is_some()).map(|(var, _)| var);
            return Ok(ForTests::Ignored(ignored.collect()));
        };
        Ok(ForTests::Taken(Taken {
            starter: parsed(STARTED_VAR, &started, starter)?,
            timers: timers.map(|text| parsed(TIMERS_VAR, &text, timers_set)).transpose()?.unwrap_or_default(),
            counts: counts.map(|text| parsed(COUNTS_VAR, &text, counts_folder)).transpose()?,
            tcp_at: tcp_at.map(|text| parsed(TCP_AT_VAR, &text, tcp_address)).transpose()?,
        }))
    }

    /// What the relay says of them, each line starting with [`NAME`],
    /// before it listens.
    pub fn said(&self) -> Vec<String> {
        match self {
            ForTests::Ignored(vars) => {
                vars.iter().map(|var| format!("{NAME}: {var} is for relays tests start only: ignored")).collect()
            }
            ForTests::Taken(taken) => vec![taken.said()],
        }
    }
}

impl Taken {
    /// `timers` with those this test set.
    pub fn timers(&self, timers: Timers) -> Timers {
        self.timers.iter().fold(timers, |timers, set| set.timer.set(timers, set.to))
    }

    /// The line saying it takes them, with each value.
    fn said(&self) -> String {
        let mut values = Vec::new();
        if !self.timers.is_empty() {
            let timers: Vec<String> = self.timers.iter().map(TimerSet::written).collect();
            values.push(format!("{TIMERS_VAR} {}", timers.join(" ")));
        }
        if let Some(counts) = &self.counts {
            values.push(format!("{COUNTS_VAR} {}", counts.display()));
        }
        if let Some(tcp_at) = self.tcp_at {
            values.push(format!("{TCP_AT_VAR} {tcp_at}"));
        }
        let taking = format!(
            "{NAME}: {STARTED_VAR} is set (by {}): this relay takes the settings for tests (for tests only)",
            self.starter
        );
        if values.is_empty() { taking } else { format!("{taking}: {}", values.join("; ")) }
    }
}

impl TimerSet {
    /// As a test writes it: `silent_for=500ms`.
    fn written(&self) -> String {
        format!("{}={}ms", self.timer.name(), self.to.as_millis())
    }
}

impl Timer {
    const ALL: [Timer; 7] = [
        Timer::ProvedWithin,
        Timer::AcceptedWithin,
        Timer::SilentFor,
        Timer::PlaceGrace,
        Timer::RefusedWithin,
        Timer::RereadEvery,
        Timer::CountEvery,
    ];

    /// Its field's name in [`Timers`].
    fn name(self) -> &'static str {
        match self {
            Timer::ProvedWithin => "proved_within",
            Timer::AcceptedWithin => "accepted_within",
            Timer::SilentFor => "silent_for",
            Timer::PlaceGrace => "place_grace",
            Timer::RefusedWithin => "refused_within",
            Timer::RereadEvery => "reread_every",
            Timer::CountEvery => "count_every",
        }
    }

    /// `timers` with this one `to`. `place_grace` here has no floor:
    /// `--place-grace`'s keeps people's machines' places, and a test sets
    /// `silent_for` beside it.
    fn set(self, timers: Timers, to: Duration) -> Timers {
        match self {
            Timer::ProvedWithin => Timers { proved_within: to, ..timers },
            Timer::AcceptedWithin => Timers { accepted_within: to, ..timers },
            Timer::SilentFor => Timers { silent_for: to, ..timers },
            Timer::PlaceGrace => Timers { place_grace: to, ..timers },
            Timer::RefusedWithin => Timers { refused_within: to, ..timers },
            Timer::RereadEvery => Timers { reread_every: to, ..timers },
            Timer::CountEvery => Timers { count_every: to, ..timers },
        }
    }
}

/// `text`, the value of `var`, parsed by `parse`, or why it can't be.
fn parsed<T>(var: &'static str, text: &OsString, parse: impl FnOnce(&str) -> Result<T, String>) -> Result<T, Refused> {
    let refused = |why| Refused { var, value: text.to_string_lossy().into_owned(), why };
    let text = text.to_str().ok_or_else(|| refused("it isn't UTF-8".to_string()))?;
    parse(text).map_err(refused)
}

/// The marker: a pid.
fn starter(text: &str) -> Result<u32, String> {
    match text.parse::<u32>() {
        Ok(0) | Err(_) => Err("it isn't a process id".to_string()),
        Ok(pid) => Ok(pid),
    }
}

/// `silent_for=500ms place_grace=300ms`: each timer at most once, each in
/// whole milliseconds, none 0 (a timer of none would end every connection
/// at once, or tick without end).
fn timers_set(text: &str) -> Result<Vec<TimerSet>, String> {
    let mut set: Vec<TimerSet> = Vec::new();
    for word in text.split_whitespace() {
        let (name, value) = word.split_once('=').ok_or_else(|| format!("{word:?} isn't name=<n>ms"))?;
        let timer = Timer::ALL.into_iter().find(|timer| timer.name() == name).ok_or_else(|| {
            let names: Vec<&str> = Timer::ALL.iter().map(|timer| timer.name()).collect();
            format!("{name:?} isn't a timer of the relay's: {}", names.join(", "))
        })?;
        let to = milliseconds(value).ok_or_else(|| format!("{name}'s {value:?} isn't milliseconds, like 500ms"))?;
        if set.iter().any(|earlier| earlier.timer == timer) {
            return Err(format!("{name} is named twice"));
        }
        set.push(TimerSet { timer, to });
    }
    Ok(set)
}

/// `500ms`: whole milliseconds, more than none.
fn milliseconds(value: &str) -> Option<Duration> {
    let digits = value.strip_suffix("ms")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms: u64 = digits.parse().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// The counts folder: absolute, and short enough that its socket's path
/// fits a Unix socket's address (104 bytes on macOS, 108 on Linux, with
/// its ending nul).
fn counts_folder(text: &str) -> Result<PathBuf, String> {
    let folder = PathBuf::from(text);
    if !folder.is_absolute() {
        return Err("it isn't an absolute path".to_string());
    }
    let socket = folder.join(COUNTS_SOCKET);
    let most = unix_socket_path_most();
    if socket.as_os_str().len() > most {
        return Err(format!("{} is longer than a Unix socket's path may be ({most} bytes)", socket.display()));
    }
    Ok(folder)
}

/// The longest path a Unix socket may be bound at: its address's room,
/// less the ending nul.
fn unix_socket_path_most() -> usize {
    // SAFETY: a sockaddr_un is plain data, valid all zeros.
    let address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_path.len() - 1
}

/// TCP's own address, whose port isn't 0: in the relay 0 means "UDP's
/// port", which this setting is to set apart.
fn tcp_address(text: &str) -> Result<SocketAddr, String> {
    let address: SocketAddr = text.parse().map_err(|e| format!("it isn't an address and port: {e}"))?;
    if address.port() == 0 {
        return Err("its port is 0, which means UDP's port".to_string());
    }
    Ok(address)
}

#[cfg(test)]
mod tests;
