//! The relay as a program: its arguments, running it in
//! the foreground, and finding its home, which `yori-relay`
//! (`crates/relay-program`) runs.
//!
//! It needs no daemon on its machine. Given a certificate it needs no
//! Yori home either; given none, it keeps a key of its own there, where `yori
//! relay` kept it, so a relay moved from `yori relay` keeps its pin.

mod counts_socket;
pub mod for_tests;
mod stopping;

use crate::server::{Identity, Log, Relay, Settings, Timers};
use anyhow::{Result, bail};
use counts_socket::CountsSocket;
pub use for_tests::Refused;
use for_tests::{ForTests, Given, Taken};
use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use stopping::STOP_WAIT;
use yori_relay_protocol::frame::{KEEPS_PLACE_MOST, SILENT_FOR};
use yori_relay_protocol::pin::Pin;

/// What the program calls itself: its log lines and errors start with it.
pub const NAME: &str = "yori-relay";

/// Where a relay listens unless told otherwise: the web's port, on every
/// address of its machine.
const LISTEN: &str = "[::]:443";

/// The least grace a relay may be given: a holder that went silent is
/// found so only `SILENT_FOR` after it was last heard, which the grace
/// counts from, so one no longer would end its place the moment it is
/// found quiet. Twice it keeps the place as long again past that.
const PLACE_GRACE_LEAST: Duration = SILENT_FOR.saturating_mul(2);

/// What the relay is given on its command line.
#[derive(clap::Args)]
pub struct Asked {
    #[command(flatten)]
    certificate: Option<CertificateFiles>,
    /// Where it listens, on UDP (QUIC) and on TCP (TLS, for machines
    /// whose network lets no UDP out) alike: one address and port.
    #[arg(long, value_name = "ADDRESS", default_value = LISTEN)]
    listen: SocketAddr,
    /// Its limits file, read again when it changes. Without one nothing
    /// is limited but the relay's own number of connections.
    #[arg(long, value_name = "FILE")]
    limits: Option<PathBuf>,
    /// How many seconds it keeps a machine's place from when that machine
    /// was last heard, for it to take the place over from another network:
    /// its listening and dials carry on if it does. From 60, since a
    /// machine is found silent only after 30, to 600, the most machines
    /// take.
    #[arg(
        long,
        value_name = "SECONDS",
        default_value_t = Timers::default().place_grace.as_secs(),
        value_parser = clap::value_parser!(u64).range(PLACE_GRACE_LEAST.as_secs()..=KEEPS_PLACE_MOST.as_secs()),
    )]
    place_grace: u64,
    /// Print the relay's pin and stop: the pin of the certificate's key,
    /// or of the relay's own key, made now if it has none yet.
    #[arg(long)]
    pin: bool,
}

/// A web certificate for the relay's name, read again when it is renewed:
/// both files or neither (each is required only when the other is given).
#[derive(clap::Args)]
struct CertificateFiles {
    /// Its certificate, then any that vouch for it, in PEM. Without one
    /// the relay shows a certificate it makes for a key of its own, kept
    /// in the Yori home (`relay.key`), and machines know it by its pin.
    #[arg(long, value_name = "FILE", required = false, requires = "key")]
    certificate: PathBuf,
    /// The certificate's private key, in PEM.
    #[arg(long, value_name = "FILE", required = false, requires = "certificate")]
    key: PathBuf,
}

/// Run a relay until it is stopped, as `asked`, its lines starting with
/// [`NAME`]. Its log, on stderr, is counts and what became of its limits
/// and certificate files: never a key or an address of anyone who
/// reached it. `--pin` prints the pin alone, on stdout. A relay a test
/// started takes the settings for tests ([`for_tests`]); one of them that
/// doesn't parse is a [`Refused`], which `yori-relay` exits 2 for.
pub async fn run(asked: Asked) -> Result<()> {
    let for_tests = ForTests::read(Given::from_environment())?;
    let taken = match &for_tests {
        ForTests::Taken(taken) => Some(started_by_its_parent(taken)?),
        ForTests::Ignored(_) => None,
    };
    let (identity, kept) = identity(&asked).await?;
    if asked.pin {
        println!("{}", identity.pin());
        return Ok(());
    }
    for line in for_tests.said() {
        eprintln!("{line}");
    }
    if let Some(kept) = kept {
        eprintln!("{NAME}: given no certificate, it shows one it made for its own key, kept in {}", kept.display());
    }
    if let Err(e) = raise_open_files() {
        eprintln!("{NAME}: it may have only as many connections over TCP as it has files open: {e}");
    }
    serve(&asked, identity, taken).await
}

/// Serve as a relay, as `asked` and the settings for tests `taken`, until
/// it is stopped: the counts socket they ask for answers meanwhile, and
/// goes with the relay.
async fn serve(asked: &Asked, identity: Identity, taken: Option<&Taken>) -> Result<()> {
    let log: Log = Arc::new(|line| eprintln!("{NAME}: {line}"));
    let timers = taken.map_or(timers(asked), |taken| taken.timers(timers(asked)));
    let tcp = taken.and_then(|taken| taken.tcp_at).unwrap_or(asked.listen);
    let settings = Settings { udp: asked.listen, tcp, identity, limits: asked.limits.clone(), timers, log };
    let relay = Relay::start(settings).await?;
    let counts_at = taken.and_then(|taken| taken.counts.as_deref());
    let counts = counts_at.map(|folder| CountsSocket::open(folder, relay.counter(), relay.log())).transpose()?;
    eprintln!("{NAME}: {}", listening(relay.udp_addr(), relay.tcp_addr(), relay.pin()));
    let mut stops = stopping::heard(taken.map(|taken| taken.starter))?;
    stopping::until_stopped(relay, &mut stops, STOP_WAIT).await;
    counts.map_or(Ok(()), CountsSocket::remove)
}

/// The settings for tests `taken`, once the process that says it started
/// this relay is found to be its parent; otherwise refused.
fn started_by_its_parent(taken: &Taken) -> Result<&Taken, Refused> {
    let parent = std::os::unix::process::parent_id();
    if parent == taken.starter {
        return Ok(taken);
    }
    Err(Refused {
        var: for_tests::STARTED_VAR,
        value: taken.starter.to_string(),
        why: format!("it isn't this relay's parent ({parent})"),
    })
}

/// The line that says where it listens, which tests read: one address
/// for both, or each apart when TCP listens elsewhere.
fn listening(udp: SocketAddr, tcp: SocketAddr, pin: Pin) -> String {
    if udp == tcp {
        return format!("listening on {udp} (UDP and TCP); its pin is {pin}");
    }
    format!("listening on {udp} (UDP) and {tcp} (TCP); its pin is {pin}")
}

/// The relay's identity as `asked` gives it, and, when it was given no
/// certificate, the file its own key is kept in. The home is looked at,
/// and made, only then.
async fn identity(asked: &Asked) -> Result<(Identity, Option<PathBuf>)> {
    if let Some(files) = &asked.certificate {
        return Ok((Identity::read(&files.certificate, &files.key).await?, None));
    }
    let home = made_home()?;
    Ok((Identity::own(&home)?, Some(Identity::own_key_file(&home))))
}

/// The relay's home, made (recursively, private to its owner) if it is
/// missing, as `yori` makes its own (`home::dir`).
fn made_home() -> Result<PathBuf> {
    let home = home_of(std::env::var_os("YORI_HOME"), std::env::var_os("HOME"))?;
    if !home.exists() {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&home)?;
    }
    Ok(home)
}

/// Where the relay's home is, given the values of `YORI_HOME` and `HOME`:
/// `YORI_HOME` as given, else `$HOME/.yori`. The same rule as `yori`'s
/// (`home::path`), written again because the two programs ship from
/// different repositories once the relay has its own; it must stay the
/// same, or a relay that moves from `yori relay` loses its key and every
/// machine pinned to it.
fn home_of(yori_home: Option<OsString>, home: Option<OsString>) -> Result<PathBuf> {
    match (yori_home, home) {
        (Some(given), _) => Ok(PathBuf::from(given)),
        (None, Some(home)) => Ok(PathBuf::from(home).join(".yori")),
        (None, None) => bail!("HOME is not set"),
    }
}

/// The relay's times, as `asked` gives them.
fn timers(asked: &Asked) -> Timers {
    Timers { place_grace: Duration::from_secs(asked.place_grace), ..Timers::default() }
}

/// Every connection over TCP holds a file descriptor, so a relay may
/// have as many as the system lets it: what bounds its connections is
/// then its own limit (`[relay] connections` in its limits file), not the
/// soft limit a login or a service starts with (often 1024).
#[cfg(target_os = "linux")]
fn raise_open_files() -> std::io::Result<()> {
    let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
    // SAFETY: `limit` is a valid rlimit for the call to write.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    limit.rlim_cur = limit.rlim_max;
    // SAFETY: `limit` is a valid rlimit for the call to read.
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Elsewhere the hard limit may be unlimited, which no soft limit may
/// be; a relay there keeps what it was started with.
#[cfg(not(target_os = "linux"))]
fn raise_open_files() -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
