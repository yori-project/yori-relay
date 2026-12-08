//! Stamps the version `yori-relay --version` says into
//! `YORI_RELAY_VERSION`, as people read it: the release version, then the
//! commit it was built from, and `local build` unless the release pipeline
//! built it:
//!
//! - `0.2.0 (a1b2c3d)`: the release pipeline's build of tag `v0.2.0`
//!   (`YORI_RELEASE=0.2.0`, which must be this crate's version);
//! - `0.2.0 (a1b2c3d, local build)`: built anywhere else, even of a
//!   tagged commit;
//! - `0.2.0`: built outside a git checkout.
//!
//! The same rule as `yori --version`'s, written again because the relay ships from a repository of its own
//! once it has one; the two must stay the same. It reruns when the
//! checkout moves to another commit, never on an edit.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
    println!("cargo:rerun-if-env-changed=YORI_RELEASE");
    println!("cargo:rerun-if-env-changed=YORI_COMMIT");
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let commit = match std::env::var("YORI_COMMIT") {
        Ok(c) if !c.is_empty() => short(&c),
        _ => {
            watch_git(&manifest);
            git(&manifest, &["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".into())
        }
    };
    let released = match std::env::var("YORI_RELEASE") {
        Ok(r) if !r.is_empty() => {
            let r = r.strip_prefix('v').unwrap_or(&r);
            assert!(
                r == version,
                "YORI_RELEASE is {r}, but the workspace's version is {version}: tag the version in Cargo.toml"
            );
            assert!(commit != "unknown", "a release is built from a git checkout (or with YORI_COMMIT set)");
            true
        }
        _ => false,
    };
    println!("cargo:rustc-env=YORI_RELAY_VERSION={}", shown(&version, &commit, released));
}

/// The version as people read it, as `yori_version::Version::shown` says
/// `yori`'s.
fn shown(version: &str, commit: &str, released: bool) -> String {
    match (commit, released) {
        ("unknown", _) => version.to_string(),
        (commit, true) => format!("{version} ({commit})"),
        (commit, false) => format!("{version} ({commit}, local build)"),
    }
}

/// The first 7 hex digits of a commit, as `git rev-parse --short=7` says it.
fn short(commit: &str) -> String {
    assert!(commit.bytes().all(|b| b.is_ascii_hexdigit()), "YORI_COMMIT must be a commit's hex digits");
    commit.chars().take(7).collect::<String>().to_ascii_lowercase()
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Rerun when HEAD moves: HEAD itself, the branch it names, and the
/// packed refs (a branch can live there instead).
fn watch_git(dir: &Path) {
    let Some(git_dir) = git(dir, &["rev-parse", "--absolute-git-dir"]) else { return };
    let git_dir = PathBuf::from(git_dir);
    let common =
        git(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).map_or(git_dir.clone(), PathBuf::from);
    println!("cargo:rerun-if-changed={}", git_dir.join("HEAD").display());
    println!("cargo:rerun-if-changed={}", common.join("packed-refs").display());
    if let Some(branch) = git(dir, &["symbolic-ref", "-q", "HEAD"]) {
        println!("cargo:rerun-if-changed={}", common.join(branch).display());
    }
}
