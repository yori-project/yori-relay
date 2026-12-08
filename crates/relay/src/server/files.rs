//! The relay's own files: its key, made
//! once and never written over, and its certificate and limits, read
//! again when they change. Private (0600) and atomic when written (a temp
//! file in the same folder, fsync, hard link, fsync the folder), and never
//! more than a file's limit read, nor a FIFO waited on.

use anyhow::{Context as _, Result, bail};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

/// The temp file a write of `path` goes through: `.<name>.<pid>.tmp`
/// beside it, as the daemon's state files' temps are named.
fn temp_for(path: &Path) -> Result<PathBuf> {
    let dir = path.parent().context("a file needs a folder")?;
    let name = path.file_name().context("a file needs a name")?.to_string_lossy();
    Ok(dir.join(format!(".{name}.{}.tmp", std::process::id())))
}

/// Write `bytes` to a new private temp file beside `path`, flushed to disk.
fn write_temp(path: &Path, bytes: &[u8]) -> Result<PathBuf> {
    use std::os::unix::fs::OpenOptionsExt as _;
    let dir = path.parent().context("a file needs a folder")?;
    if !dir.is_dir() {
        bail!("{} is gone, so {} isn't written", dir.display(), path.display());
    }
    let tmp = temp_for(path)?;
    let written = (|| -> std::io::Result<()> {
        // Made anew: a temp left by a write that died is replaced, never reused.
        let _ = std::fs::remove_file(&tmp);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("writing {}", path.display()));
    }
    Ok(tmp)
}

fn sync_dir(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        Some(dir) => std::fs::File::open(dir)?.sync_all(),
        None => Ok(()),
    }
}

/// Make `path` with `bytes` (0600), atomically, only if there is no file
/// there: an existing one is never written over (`Ok(false)`).
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<bool> {
    let tmp = write_temp(path, bytes)?;
    // A hard link fails if the name is taken, where a rename would replace it.
    let linked = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    match linked {
        Ok(()) => {
            sync_dir(path).with_context(|| format!("writing {}", path.display()))?;
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e).with_context(|| format!("writing {}", path.display())),
    }
}

/// What reading a file found.
#[derive(Debug)]
pub enum Read {
    /// There is no such file.
    Missing,
    Bytes(Vec<u8>),
    /// There is one, but it can't be read, and why (it is left as it is).
    Unreadable(String),
}

/// Read `path`, at most `max` bytes: a longer file, or one that isn't a
/// regular file, can't be read. It is opened without following a symlink
/// (one is refused, a dangling one too), without waiting (a FIFO never
/// holds a daemon up) and without becoming anyone's controlling terminal,
/// then checked to be a regular file before anything is read.
pub fn read_capped(path: &Path, max: u64) -> Read {
    read_opened(path, max, libc::O_NOFOLLOW)
}

/// As [`read_capped`], but a symlink is followed, to a regular file of at
/// most `max` bytes: for a file that holds no secret and that dotfile
/// managers link (`config.toml`).
pub fn read_capped_following(path: &Path, max: u64) -> Read {
    read_opened(path, max, 0)
}

fn read_opened(path: &Path, max: u64, follow: libc::c_int) -> Read {
    use std::os::unix::fs::OpenOptionsExt as _;
    let opened =
        std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | follow).open(path);
    let file = match opened {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Read::Missing,
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Read::Unreadable("it is a symbolic link, which isn't followed".into());
        }
        Err(e) => return Read::Unreadable(format!("it can't be opened: {e}")),
    };
    match file.metadata() {
        Ok(m) if !m.is_file() => return Read::Unreadable("it isn't a regular file".into()),
        Ok(m) if m.len() > max => {
            return Read::Unreadable(format!("it is {} bytes, more than the {max} read", m.len()));
        }
        Ok(_) => {}
        Err(e) => return Read::Unreadable(format!("it can't be read: {e}")),
    }
    let mut bytes = Vec::new();
    // At most one byte past the limit, in case it grew since.
    match file.take(max + 1).read_to_end(&mut bytes) {
        Ok(_) if bytes.len() as u64 > max => Read::Unreadable(format!("it is more than the {max} bytes read")),
        Ok(_) => Read::Bytes(bytes),
        Err(e) => Read::Unreadable(format!("it can't be read: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    /// A fresh scratch folder (0700), removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(what: &str) -> Scratch {
            use std::os::unix::fs::DirBuilderExt as _;
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("yori-relay-{what}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
            Scratch(dir)
        }

        /// Every name in it, sorted.
        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> =
                std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into()).collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_new_file_never_writes_over_one_that_is_there() {
        let dir = Scratch::new("new");
        let path = dir.0.join("device.key");
        assert!(write_new(&path, b"first").unwrap());
        assert!(!write_new(&path, b"second").unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(dir.names(), ["device.key"]);
    }

    #[test]
    fn reading_is_capped_and_only_of_a_regular_file() {
        let dir = Scratch::new("read");
        let path = dir.0.join("f");
        assert!(matches!(read_capped(&path, 4), Read::Missing));
        std::fs::write(&path, b"1234").unwrap();
        assert!(matches!(read_capped(&path, 4), Read::Bytes(b) if b == b"1234"));
        assert!(matches!(read_capped(&path, 3), Read::Unreadable(why) if why.contains("more than the 3")));
        assert!(matches!(read_capped(&dir.0, 4), Read::Unreadable(why) if why.contains("regular file")));
    }

    /// A FIFO there (opening one to read waits for a writer), a symlink to
    /// a file, and a dangling one: each refused at once, never waited on.
    fn odd_files(dir: &Path, name: &str) -> Vec<(&'static str, PathBuf)> {
        let mut made = Vec::new();
        let fifo = dir.join(format!("fifo-{name}"));
        let c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0, "mkfifo");
        made.push(("fifo", fifo));
        let target = dir.join(format!("target-{name}"));
        std::fs::write(&target, b"x").unwrap();
        let link = dir.join(format!("link-{name}"));
        std::os::unix::fs::symlink(&target, &link).unwrap();
        made.push(("symlink", link));
        let dangling = dir.join(format!("dangling-{name}"));
        std::os::unix::fs::symlink(dir.join("nowhere"), &dangling).unwrap();
        made.push(("dangling symlink", dangling));
        made
    }

    #[test]
    fn a_fifo_or_a_symlink_is_refused_at_once() {
        let dir = Scratch::new("odd");
        for (what, path) in odd_files(&dir.0, "f") {
            let started = std::time::Instant::now();
            assert!(matches!(read_capped(&path, 64), Read::Unreadable(_)), "{what}");
            // Followed, a symlink to a regular file reads; nothing else does.
            match (what, read_capped_following(&path, 64)) {
                ("symlink", Read::Bytes(b)) => assert_eq!(b, b"x"),
                ("dangling symlink", Read::Missing) | ("fifo", Read::Unreadable(_)) => {}
                (what, other) => panic!("{what} followed: {other:?}"),
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(1), "{what} was waited on");
        }
        // A symlink to a FIFO, followed, is refused at once too.
        let fifo = odd_files(&dir.0, "g").remove(0).1;
        let link = dir.0.join("to-fifo");
        std::os::unix::fs::symlink(&fifo, &link).unwrap();
        assert!(matches!(read_capped_following(&link, 64), Read::Unreadable(why) if why.contains("regular file")));
    }
}
