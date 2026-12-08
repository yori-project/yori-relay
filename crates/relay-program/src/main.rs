//! `yori-relay`: a relay in the foreground, a program of
//! its own. It parses its command line, sets up its runtime, runs the
//! relay library's program (`yori_relay::program`) and says how that
//! ended: an argument error exits 2, as clap does, and so does a setting
//! for tests it can't take; any other failure prints
//! `yori-relay: <error>` with its causes and exits 1.

use clap::Parser;
use yori_relay::program::{self, Asked, NAME};

/// How it exits when it failed.
const FAILED: i32 = 1;

/// How it exits when it was given what it can't take, as clap exits for
/// an argument.
const WRONG_SETTING: i32 = 2;

/// Run a relay in the foreground: it passes packets it can't read between
/// machines that can't reach each other. It needs no daemon.
#[derive(Parser)]
#[command(name = NAME, version = env!("YORI_RELAY_VERSION"))]
struct Line {
    #[command(flatten)]
    asked: Asked,
}

fn main() {
    let line = Line::parse();
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(e) => fail(&format!("starting the async runtime: {e}")),
    };
    if let Err(e) = runtime.block_on(program::run(line.asked)) {
        let code = if e.is::<program::Refused>() { WRONG_SETTING } else { FAILED };
        eprintln!("{NAME}: {e:#}");
        std::process::exit(code);
    }
}

fn fail(why: &str) -> ! {
    eprintln!("{NAME}: {why}");
    std::process::exit(FAILED);
}
