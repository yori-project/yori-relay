//! The key a relay keeps when given no certificate, and the certificate it
//! signs itself for that key each time it starts. Machines know such a relay by
//! its pin, the SHA-256 of the key, which is all of the certificate they check;
//! so the key is what must last, and the certificate is only its wrapping.
//!
//! The key is kept as a device key is: made once, written privately and
//! atomically, never written over, never said, and read without
//! following a link or waiting on what isn't a regular file.

use super::Identity;
use crate::server::files::{self as fs, Read};
use anyhow::{Context as _, Result, bail};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The relay's key in its home.
const KEY_FILE: &str = "relay.key";

/// The most of a key file read: a key is a few hundred bytes.
const MAX_KEY_FILE: u64 = 16 << 10;

/// What the certificate it makes is for: nothing a machine checks.
const COMMON_NAME: &str = "yori relay";

impl Identity {
    /// The relay's own key in `home`, made there the first time, and a
    /// certificate it signs itself for that key.
    pub fn own(home: &Path) -> Result<Identity> {
        let key = own_key(&home.join(KEY_FILE))?;
        let mut made = rcgen::CertificateParams::new(Vec::<String>::new()).context("making a certificate")?;
        made.distinguished_name.push(rcgen::DnType::CommonName, COMMON_NAME);
        let certificate = made.self_signed(&key).context("making a certificate")?;
        let private = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        Identity::new(vec![certificate.der().clone()], private)
    }

    /// Where [`Identity::own`] keeps the key in `home`.
    pub fn own_key_file(home: &Path) -> PathBuf {
        home.join(KEY_FILE)
    }
}

/// The key at `path`, made if there is none. One that can't be read is
/// left as it is, and said, never replaced.
fn own_key(path: &Path) -> Result<rcgen::KeyPair> {
    // Read; if there is none, make one; if one appeared meanwhile, read
    // that. Never more.
    for _ in 0..2 {
        match fs::read_capped(path, MAX_KEY_FILE) {
            Read::Bytes(bytes) => return key_from(&Zeroizing::new(bytes), path),
            Read::Unreadable(why) => bail!("the relay's key {} can't be read: {why}", path.display()),
            Read::Missing => {
                let key = rcgen::KeyPair::generate().context("making the relay's key")?;
                if fs::write_new(path, Zeroizing::new(key.serialize_pem()).as_bytes())? {
                    return Ok(key);
                }
            }
        }
    }
    bail!("the relay's key {} is there but can't be read", path.display())
}

/// The key `bytes` hold. Nothing of them is ever said.
fn key_from(bytes: &[u8], path: &Path) -> Result<rcgen::KeyPair> {
    let unusable = || anyhow::anyhow!("the relay's key {} isn't a private key in PEM", path.display());
    let text = std::str::from_utf8(bytes).map_err(|_| unusable())?;
    rcgen::KeyPair::from_pem(text).map_err(|_| unusable())
}
