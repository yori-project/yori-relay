//! Tests only: golden bytes, what a released build wrote, kept as files in
//! the crate's `golden/<release>/` that every later build is held to.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The variable that lets [`GoldenFolder::check`] write a golden file that
/// isn't there yet: `YORI_GOLDEN=write`.
const WRITE_VARIABLE: &str = "YORI_GOLDEN";

/// What [`GoldenFolder::check`] does with a file that isn't there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Missing {
    Fails,
    Written,
}

impl Missing {
    fn from_environment() -> Missing {
        match std::env::var(WRITE_VARIABLE) {
            Ok(value) if value == "write" => Missing::Written,
            _ => Missing::Fails,
        }
    }
}

/// A folder of golden files, such as `golden/0.1.0`.
pub(crate) struct GoldenFolder {
    dir: PathBuf,
}

impl GoldenFolder {
    /// The crate's folder of `release`'s golden files.
    pub(crate) fn of(release: &str) -> GoldenFolder {
        GoldenFolder { dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("golden").join(release) }
    }

    /// Fail unless the file `name` holds exactly `bytes`. With
    /// `YORI_GOLDEN=write` in the environment, a file that isn't there yet
    /// is written with them, and one that is there is still compared:
    /// once written, a file is that release's bytes, and nothing rewrites
    /// it.
    pub(crate) fn check(&self, name: &str, bytes: &[u8]) {
        self.check_or(name, bytes, Missing::from_environment());
    }

    fn check_or(&self, name: &str, bytes: &[u8], missing: Missing) {
        let path = self.dir.join(name);
        if missing == Missing::Written && written_new(&path, bytes) {
            return;
        }
        assert_eq!(self.read(name), bytes, "{} differs from its golden bytes", path.display());
    }

    /// The bytes of the golden file `name`.
    pub(crate) fn read(&self, name: &str) -> Vec<u8> {
        let path = self.dir.join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
    }

    /// The names of the files in the folder `sub` of this one, sorted.
    pub(crate) fn names(&self, sub: &str) -> Vec<String> {
        let dir = self.dir.join(sub);
        let entries = std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("listing {}: {e}", dir.display()));
        let mut names: Vec<String> = entries
            .map(|entry| format!("{sub}/{}", entry.expect("a folder entry").file_name().to_string_lossy()))
            .collect();
        names.sort();
        names
    }
}

/// Write `bytes` as the new file `path`, its folders made first; false,
/// writing nothing, when the file is already there.
fn written_new(path: &Path, bytes: &[u8]) -> bool {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap_or_else(|e| panic!("making {}: {e}", dir.display()));
    }
    let created = std::fs::OpenOptions::new().write(true).create_new(true).open(path);
    let mut file = match created {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return false,
        Err(e) => panic!("writing {}: {e}", path.display()),
    };
    file.write_all(bytes).unwrap_or_else(|e| panic!("writing {}: {e}", path.display()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A golden folder of its own in the system's temporary folder, gone
    /// when dropped.
    struct Scratch(GoldenFolder);

    impl Scratch {
        fn new(test: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("yori-golden-{}-{test}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Scratch(GoldenFolder { dir })
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.dir);
        }
    }

    #[test]
    fn writing_makes_only_the_files_not_there_and_never_changes_one_that_is() {
        let scratch = Scratch::new("write");
        scratch.0.check_or("kind/frame.bin", b"released", Missing::Written);
        assert_eq!(scratch.0.read("kind/frame.bin"), b"released");
        scratch.0.check_or("kind/frame.bin", b"released", Missing::Written);

        let changed = std::panic::catch_unwind(|| scratch.0.check_or("kind/frame.bin", b"changed", Missing::Written));
        assert!(changed.is_err(), "a changed encoding passed with writing on");
        assert_eq!(scratch.0.read("kind/frame.bin"), b"released", "the released bytes were rewritten");
    }

    #[test]
    fn without_writing_a_file_not_there_fails_and_none_is_made() {
        let scratch = Scratch::new("compare");
        let missing = std::panic::catch_unwind(|| scratch.0.check_or("frame.bin", b"new", Missing::Fails));
        assert!(missing.is_err(), "a missing golden file passed");
        assert!(!scratch.0.dir.join("frame.bin").exists());
    }
}
