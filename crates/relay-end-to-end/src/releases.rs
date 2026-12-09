//! A published release's program for this system, fetched and checked: Yori's
//! `yori` ([`YORI`]) or the relay's own `yori-relay` ([`RELAY`]). First its
//! signed list (`SHA256SUMS`, whose signature `SHA256SUMS.minisig` must be
//! the release key's and say `<program> <version> <commit>`), then the
//! build, against the list's SHA-256. Fetched once into
//! `${XDG_CACHE_HOME:-~/.cache}/yori-relay/<program's folder>/<version>/`,
//! each file under a temporary name renamed into place once it checks, and
//! checked again on every use.
//!
//! The release key is this crate's own copy of `release.pub`: a new key is
//! put here too.

use anyhow::{Context as _, Result, anyhow, bail};
use sha2::{Digest as _, Sha256};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

/// A program whose releases are fetched: where they are published, the
/// name their signatures say, and the folder of the cache they are kept in.
pub struct Program {
    releases: &'static str,
    name: &'static str,
    cache: &'static str,
}

/// Yori's joint releases, published in the app's repository: their `yori`
/// runs the daemon.
pub const YORI: Program =
    Program { releases: "https://github.com/yori-project/yori/releases", name: "yori", cache: "daemon-releases" };

/// The relay's own releases.
pub const RELAY: Program = Program {
    releases: "https://github.com/yori-project/yori-relay/releases",
    name: "yori-relay",
    cache: "relay-releases",
};

/// The key releases are signed with, minisign's format: its key line second.
const KEY: &str = include_str!("../release.pub");

/// The signed list of every build's SHA-256, and its signature.
const SUMS: &str = "SHA256SUMS";
const SIGNATURE: &str = "SHA256SUMS.minisig";

/// The longest a fetch may take.
const FETCH_SECONDS: &str = "300";

/// This system's build, where a Yori release runs, and a relay's.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const BUILD: &str = "yori-linux-x86_64";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub const RELAY_BUILD: &str = "yori-relay-linux-x86_64";
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub const BUILD: &str = "yori-linux-aarch64";
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
pub const RELAY_BUILD: &str = "yori-relay-linux-aarch64";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const BUILD: &str = "yori-macos-aarch64";
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const RELAY_BUILD: &str = "yori-relay-macos-aarch64";

/// Which release: a version, or the latest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    Latest,
    Version(String),
}

/// A release's program for this system, checked: its version, as its
/// signature says, and where it is.
pub struct Released {
    pub version: String,
    pub path: PathBuf,
}

/// `which` release of `program` for this system (`build`), fetched and
/// checked. The latest is resolved once, by the version its signature says,
/// and fetched by that version, so a release published meanwhile can't mix
/// two.
pub async fn fetched(program: &Program, which: &Which, build: &str) -> Result<Released> {
    let cache = cache(program)?;
    let version = match which {
        Which::Version(version) => version.clone(),
        Which::Latest => latest_version(program, &cache).await?,
    };
    let release = Release { program, version };
    let dir = cache.join(&release.version);
    tokio::fs::create_dir_all(&dir).await.with_context(|| format!("making {}", dir.display()))?;
    let list = signed_list(&release, &dir).await?;
    let path = kept_or_fetched(&release, &list, build, &dir).await?;
    tokio::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).await?;
    Ok(Released { version: release.version, path })
}

/// One release of a program, by its version.
struct Release<'a> {
    program: &'a Program,
    version: String,
}

/// Where `file` of `which` release of `program` is fetched from.
fn address(program: &Program, which: &Which, file: &str) -> String {
    let releases = program.releases;
    match which {
        Which::Latest => format!("{releases}/latest/download/{file}"),
        Which::Version(version) => format!("{releases}/download/v{version}/{file}"),
    }
}

/// Where `program`'s fetched releases are kept between runs.
fn cache(program: &Program) -> Result<PathBuf> {
    let base = match std::env::var_os("XDG_CACHE_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME").context("no HOME to keep a release under")?).join(".cache"),
    };
    Ok(base.join("yori-relay").join(program.cache))
}

/// The version the signature of `program`'s latest release says. Not yet
/// trusted: the list of that version is checked after.
async fn latest_version(program: &Program, cache: &Path) -> Result<String> {
    tokio::fs::create_dir_all(cache).await.with_context(|| format!("making {}", cache.display()))?;
    let fetching = Fetching::in_folder(cache).await?;
    let signature = fetching.0.join(SIGNATURE);
    fetch(&address(program, &Which::Latest, SIGNATURE), &signature)
        .await
        .context("the latest release can't be known without fetching its signature")?;
    let text = tokio::fs::read_to_string(&signature).await?;
    let comment = decoded(&text)?.trusted_comment().to_string();
    match comment.split_whitespace().collect::<Vec<_>>()[..] {
        [name, version, ..] if name == program.name => Ok(version.to_string()),
        _ => bail!("the latest release's signature doesn't say a version of {} ({comment:?})", program.name),
    }
}

/// `release`'s list, each build's SHA-256 by name: from `dir` when it is
/// kept there and still checks, else fetched and renamed into place.
async fn signed_list(release: &Release<'_>, dir: &Path) -> Result<Vec<(String, String)>> {
    if let Ok(list) = checked_in(release, dir).await {
        return Ok(list);
    }
    let fetching = Fetching::in_folder(dir).await?;
    let version = &release.version;
    for file in [SUMS, SIGNATURE] {
        let url = address(release.program, &Which::Version(version.clone()), file);
        fetch(&url, &fetching.0.join(file)).await.with_context(|| format!("release {version} couldn't be fetched"))?;
    }
    let list = checked_in(release, &fetching.0).await?;
    fetching.renamed_into(dir, &[SUMS, SIGNATURE]).await?;
    Ok(list)
}

/// The list in `dir`, checked with the release key as `release`'s.
async fn checked_in(release: &Release<'_>, dir: &Path) -> Result<Vec<(String, String)>> {
    let sums = tokio::fs::read(dir.join(SUMS)).await?;
    let signature = tokio::fs::read_to_string(dir.join(SIGNATURE)).await?;
    checked(&release_key()?, release, &sums, &signature)
}

/// The key every published release is signed with: this crate's copy.
fn release_key() -> Result<minisign_verify::PublicKey> {
    let key = KEY.lines().nth(1).map(str::trim).filter(|line| !line.is_empty()).context("release.pub has no key")?;
    minisign_verify::PublicKey::from_base64(key).map_err(|e| anyhow!("release.pub's key: {e}"))
}

/// `sums` checked against `signature` with `key`, as `release`: each
/// build's SHA-256 and name.
fn checked(
    key: &minisign_verify::PublicKey,
    release: &Release<'_>,
    sums: &[u8],
    signature: &str,
) -> Result<Vec<(String, String)>> {
    let signature = decoded(signature)?;
    key.verify(sums, &signature, false).map_err(|e| anyhow!("{SUMS} isn't signed by the release key: {e}"))?;
    let comment = signature.trusted_comment();
    let (name, version) = (release.program.name, &release.version);
    match comment.split_whitespace().collect::<Vec<_>>()[..] {
        [program, said, _commit] if program == name && said == version => {}
        _ => bail!("{SUMS} is signed as {comment:?}, not as release {version} of {name}"),
    }
    listed(sums)
}

fn decoded(signature: &str) -> Result<minisign_verify::Signature> {
    minisign_verify::Signature::decode(signature).map_err(|e| anyhow!("{SIGNATURE} isn't a minisign signature: {e}"))
}

/// Each build's SHA-256 (lower-case hex) and name, as `sums` lists them.
fn listed(sums: &[u8]) -> Result<Vec<(String, String)>> {
    let text = std::str::from_utf8(sums).context("SHA256SUMS isn't text")?;
    let line_of = |line: &str| -> Result<(String, String)> {
        let (sha, name) = line.split_once(char::is_whitespace).with_context(|| format!("{line:?} isn't a checksum"))?;
        let name = name.trim_start().trim_start_matches('*');
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            bail!("{line:?} isn't a checksum");
        }
        Ok((sha.to_ascii_lowercase(), name.to_string()))
    };
    text.lines().filter(|line| !line.trim().is_empty()).map(line_of).collect()
}

/// The build `name` of `release`: from `dir` when it is kept there and
/// matches `list`, else fetched, checked and renamed into place.
async fn kept_or_fetched(release: &Release<'_>, list: &[(String, String)], name: &str, dir: &Path) -> Result<PathBuf> {
    let version = &release.version;
    let want = list.iter().find(|(_, file)| file == name).map(|(sha, _)| sha.clone());
    let want = want.with_context(|| format!("release {version} has no {name}"))?;
    let kept = dir.join(name);
    if is_kept(&kept, &want).await? {
        return Ok(kept);
    }
    let fetching = Fetching::in_folder(dir).await?;
    let fetched = fetching.0.join(name);
    fetch(&address(release.program, &Which::Version(version.clone()), name), &fetched).await?;
    let got = sha256_of(&fetched).await?;
    if got != want {
        bail!("{name} of release {version} has SHA-256 {got}, not the signed {want}");
    }
    fetching.renamed_into(dir, &[name]).await?;
    Ok(kept)
}

/// Whether `path` is there with the SHA-256 `want`.
async fn is_kept(path: &Path, want: &str) -> Result<bool> {
    Ok(tokio::fs::try_exists(path).await? && sha256_of(path).await? == want)
}

async fn sha256_of(path: &Path) -> Result<String> {
    let bytes = tokio::fs::read(path).await.with_context(|| format!("reading {}", path.display()))?;
    Ok(Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Fetch `url` into `to` with `curl`, else `wget`.
async fn fetch(url: &str, to: &Path) -> Result<()> {
    let curl = tokio::process::Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--location", "--max-time", FETCH_SECONDS, "--output"])
        .arg(to)
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .await;
    let out = match curl {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => tokio::process::Command::new("wget")
            .args(["--quiet", "--timeout", FETCH_SECONDS, "--output-document"])
            .arg(to)
            .arg(url)
            .stdin(Stdio::null())
            .output()
            .await
            .context("fetching a release needs curl or wget, and neither is here")?,
        Err(e) => return Err(e).context("running curl"),
    };
    if !out.status.success() {
        bail!("fetching {url} failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

/// A folder of a fetch's own, beside where what it fetches goes, removed
/// when dropped with whatever a failed fetch left in it.
struct Fetching(PathBuf);

impl Fetching {
    async fn in_folder(dir: &Path) -> Result<Fetching> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
        let path = dir.join(format!(".fetching-{}-{now}", std::process::id()));
        tokio::fs::create_dir(&path).await.with_context(|| format!("making {}", path.display()))?;
        Ok(Fetching(path))
    }

    async fn renamed_into(self, dir: &Path, names: &[&str]) -> Result<()> {
        for name in names {
            let to = dir.join(name);
            tokio::fs::rename(self.0.join(name), &to)
                .await
                .with_context(|| format!("putting {} in place", to.display()))?;
        }
        Ok(())
    }
}

impl Drop for Fetching {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
