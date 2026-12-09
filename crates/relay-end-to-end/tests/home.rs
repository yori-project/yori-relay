//! A folder of a test's own, for a released program's home and what it
//! says: under `/tmp`, so a daemon's socket path fits a Unix socket's, and
//! removed when dropped.

use std::path::PathBuf;

pub struct Home(pub PathBuf);

impl Home {
    /// A new one, its name saying what it is `purpose`.
    pub fn new(purpose: &str) -> Home {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let path = PathBuf::from(format!("/tmp/yori-e2e-{purpose}-{}-{now}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Home(path)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
