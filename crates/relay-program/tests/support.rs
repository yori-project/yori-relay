//! Running the built `yori-relay`: with only the environment a test gives
//! it, what it says on stderr, and how to reach it once it listens.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::{BufRead as _, BufReader, Read as _};
use std::net::SocketAddr;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use yori_relay::by_hand::waiting::{WAIT, eventually};
use yori_relay::by_hand::{At, Over};
use yori_relay::program::for_tests;
use yori_relay::server::Counts;
use yori_relay_protocol::Pin;
use yori_relay_protocol::handshake::check::Check;

/// How often a program that should end is looked at.
const POLL: Duration = Duration::from_millis(10);

/// The built `yori-relay`, its environment only `environment`: no
/// `YORI_HOME` or `HOME` unless a test gives it one.
pub fn relay(environment: &[(&str, &Path)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_yori-relay"));
    command.env_clear().envs(environment.iter().copied()).stdin(Stdio::null());
    command
}

/// What `command` printed and how it ended, failing the test if it is
/// still running after [`WAIT`].
pub fn exited(command: &mut Command) -> Output {
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let deadline = Instant::now() + WAIT;
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            panic!("it ran on: {command:?}");
        }
        std::thread::sleep(POLL);
    }
    child.wait_with_output().unwrap()
}

/// The pin `yori-relay --pin` printed, given `environment` and `extra`;
/// or how it ended and what it said, when it failed.
pub fn pin_in(environment: &[(&str, &Path)], extra: &[&OsStr]) -> Result<Pin, (Option<i32>, String)> {
    let output = exited(relay(environment).arg("--pin").args(extra));
    if !output.status.success() {
        return Err((output.status.code(), String::from_utf8_lossy(&output.stderr).into_owned()));
    }
    Ok(Pin::parse(&String::from_utf8(output.stdout).unwrap()).unwrap())
}

/// A certificate the relay signed itself, and its key, as PEM files.
pub struct CertificateFiles {
    pub certificate: PathBuf,
    pub key: PathBuf,
}

impl CertificateFiles {
    /// Made now, in `folder`.
    pub fn made_in(folder: &Path) -> CertificateFiles {
        let made = rcgen::generate_simple_self_signed(vec!["relay.invalid".to_string()]).unwrap();
        let (certificate, key) = (folder.join("relay.pem"), folder.join("relay.key"));
        std::fs::write(&certificate, made.cert.pem()).unwrap();
        std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
        CertificateFiles { certificate, key }
    }

    /// The relay given them: `--certificate <file> --key <file>`.
    pub fn arguments(&self) -> [&OsStr; 4] {
        [OsStr::new("--certificate"), self.certificate.as_os_str(), OsStr::new("--key"), self.key.as_os_str()]
    }
}

/// A `yori-relay` started, and what it wrote to stderr; killed when
/// dropped.
pub struct Running {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Running {
    /// `command`, listening on 127.0.0.1 at a port the OS picks.
    pub fn start(mut command: Command) -> Running {
        command.args(["--listen", "127.0.0.1:0"]).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let (stderr, heard) = (child.stderr.take().unwrap(), lines.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                heard.lock().unwrap().push(line);
            }
        });
        Running { child, lines }
    }

    /// Everything it has said so far.
    pub fn said(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }

    /// Where it is over UDP, known by its pin, from the line it says once
    /// it listens: `yori-relay: listening on <address> (UDP and TCP); its
    /// pin is sha256:…`.
    pub async fn listening(&self) -> At {
        let line = eventually(async || {
            let lines = self.lines.lock().unwrap().clone();
            lines
                .iter()
                .find_map(|line| line.strip_prefix("yori-relay: listening on ").map(str::to_string))
                .ok_or(lines)
        });
        let line = line.await.unwrap_or_else(|lines| panic!("it never said where it listens: {lines:#?}"));
        let words: Vec<&str> = line.split_whitespace().collect();
        let address: SocketAddr = words[0].parse().unwrap();
        let pin = Pin::parse(words.last().unwrap()).unwrap();
        let offers = yori_relay_protocol::major::SPOKEN.to_vec();
        At { address, host: address.ip().to_string(), check: Check::Pinned(pin), over: Over::Udp, offers }
    }
}

impl Running {
    /// Send it `signal`.
    pub fn signal(&self, signal: libc::c_int) {
        let pid = libc::pid_t::try_from(self.child.id()).unwrap();
        // SAFETY: a signal to the process this test started and still holds.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0, "{}", std::io::Error::last_os_error());
    }

    /// How it exited, once it did, within `within`; `None` if it still
    /// runs then.
    pub fn exited_within(&mut self, within: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + within;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(POLL);
        }
    }

    /// The line it said that starts with `start`, waited for.
    pub async fn line_starting(&self, start: &str) -> String {
        let found = eventually(async || {
            let lines = self.lines.lock().unwrap().clone();
            lines.iter().find(|line| line.starts_with(start)).cloned().ok_or(lines)
        });
        found.await.unwrap_or_else(|lines| panic!("it never said {start:?}: {lines:#?}"))
    }
}

/// The environment of a relay a test started: the marker, naming this
/// test's process, its parent, and these settings for tests.
pub fn started_by_this_test(settings: &[(&str, &OsStr)]) -> Command {
    let mut command = relay(&[]);
    command.env(for_tests::STARTED_VAR, std::process::id().to_string()).envs(settings.iter().copied());
    command
}

/// The counts the relay answers on its counts socket in `folder`, with
/// every name it says; failing the test on a name it doesn't know, or one
/// it doesn't say.
pub fn counts_in(folder: &Path) -> Counts {
    let mut answer = String::new();
    let mut asking = UnixStream::connect(folder.join(for_tests::COUNTS_SOCKET)).unwrap();
    asking.read_to_string(&mut answer).unwrap();
    let line = answer.strip_suffix('\n').unwrap_or_else(|| panic!("an answer that isn't one line: {answer:?}"));
    let mut said: HashMap<&str, u64> = HashMap::new();
    for pair in line.split(' ') {
        let (name, value) = pair.split_once('=').unwrap_or_else(|| panic!("{pair:?} in {line:?}"));
        assert!(said.insert(name, value.parse().unwrap()).is_none(), "{name} twice in {line:?}");
    }
    let mut count = |name: &str| said.remove(name).unwrap_or_else(|| panic!("no {name} in {line:?}"));
    // Every field, with no `..`: a new count fails to build here until the
    // answer has it.
    let counts = Counts {
        connections: count("connections"),
        listening: count("listening"),
        dials: count("dials"),
        quiet: count("quiet"),
        ranges: count("ranges"),
        packets: count("packets"),
        bytes: count("bytes"),
        held: count("held"),
        dropped: count("dropped"),
        refused: count("refused"),
        full: count("full"),
        unproved: count("unproved"),
        too_fast: count("too_fast"),
        relay_too_fast: count("relay_too_fast"),
        over_share: count("over_share"),
        unremembered: count("unremembered"),
        relay_unproved: count("relay_unproved"),
        unproved_ended: count("unproved_ended"),
        gone_unproved: count("gone_unproved"),
        quiet_ended: count("quiet_ended"),
        taken_over: count("taken_over"),
        left: count("left"),
        listener_back: count("listener_back"),
        quiet_ended_for_key: count("quiet_ended_for_key"),
        unknown: count("unknown"),
    };
    assert!(said.is_empty(), "names it doesn't know: {said:?}");
    counts
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
