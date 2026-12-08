//! The counts socket of a relay a test started: a test
//! asks for the relay's counts by connecting to it. The connection is the
//! question: the relay reads nothing from it, takes its counts once it
//! accepted the connection, writes one line ([`crate::server::Counts::
//! answer`]) and closes it. So a count asked after a moment includes
//! everything the relay had done by then, which its log, said only every
//! `count_every` and only when the counts changed, can't say.
//!
//! It answers counts only, which the log already tells.

use super::for_tests::COUNTS_SOCKET;
use crate::server::{Counter, Log};
use anyhow::{Context as _, Result};
use std::os::unix::fs::DirBuilderExt as _;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt as _;
use tokio::net::UnixListener;
use tokio::task::JoinHandle;

/// A counts socket answering, in a folder of its own.
pub struct CountsSocket {
    folder: PathBuf,
    socket: PathBuf,
    answering: JoinHandle<()>,
}

impl CountsSocket {
    /// Make `folder`, private to its owner from its making (made with the
    /// mode, never a `chmod` after: whatever mode `bind` gives the socket,
    /// nobody else reaches it; a `umask` around `bind` would change it for
    /// every thread of the relay), and answer `counter`'s counts on a socket
    /// in it. A folder that exists is refused: it never removes what it
    /// didn't make.
    pub fn open(folder: &Path, counter: Counter, log: Log) -> Result<CountsSocket> {
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(folder)
            .with_context(|| format!("making the counts folder {}", folder.display()))?;
        let socket = folder.join(COUNTS_SOCKET);
        let listener = match UnixListener::bind(&socket) {
            Ok(listener) => listener,
            Err(e) => {
                // It made the folder, and nothing is in it.
                let _ = std::fs::remove_dir(folder);
                return Err(e).with_context(|| format!("answering counts at {}", socket.display()));
            }
        };
        let answering = tokio::spawn(answer(listener, counter, log));
        Ok(CountsSocket { folder: folder.to_path_buf(), socket, answering })
    }

    /// Stop answering, and remove the socket and the folder.
    pub fn remove(self) -> Result<()> {
        self.answering.abort();
        std::fs::remove_file(&self.socket).with_context(|| format!("removing {}", self.socket.display()))?;
        std::fs::remove_dir(&self.folder).with_context(|| format!("removing {}", self.folder.display()))
    }
}

/// Answer each connection to `listener` with the counts taken once it is
/// accepted. A connection that went away first misses its answer, which
/// only it asked for.
async fn answer(listener: UnixListener, counter: Counter, log: Log) {
    loop {
        let mut asking = match listener.accept().await {
            Ok((asking, _)) => asking,
            Err(e) => {
                log(format!("the counts socket answers no more: {e}"));
                return;
            }
        };
        let line = format!("{}\n", counter.counts().answer());
        let _ = asking.write_all(line.as_bytes()).await;
    }
}
