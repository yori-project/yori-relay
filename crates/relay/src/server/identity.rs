//! A relay's own certificate and key: an ordinary web certificate for the
//! relay's name, read from files that are read again when they are renewed; or,
//! for a relay that machines know by its pin, any certificate at all, down to
//! one the relay makes for itself from a key it keeps ([`Identity::own`]).

mod own;
mod showing;

pub(crate) use showing::{CertificateFiles, Showing, Shown};

use anyhow::{Context as _, Result, bail};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::sign::CertifiedKey;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use yori_relay_protocol::pin::Pin;
use yori_relay_protocol::proof::KnownAs;
use zeroize::Zeroizing;

/// The most of a certificate or key file read: a chain is a few KiB.
const MAX_FILE: u64 = 64 << 10;

/// What a relay shows the machines that connect to it.
pub struct Identity {
    loaded: Loaded,
    /// The files it was read from, read again when they change, and what
    /// they held; none for one given whole or made by the relay.
    files: Option<(Files, Read)>,
}

/// Where a certificate and its key were read from.
#[derive(Clone)]
pub(crate) struct Files {
    pub certificate: PathBuf,
    pub key: PathBuf,
}

/// What a certificate file and a key file hold, as read: the key's bytes
/// are wiped when they go.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Read {
    pub certificate: Vec<u8>,
    pub key: Zeroizing<Vec<u8>>,
}

impl Identity {
    /// The certificate chain and private key in two PEM files, which are
    /// read again while the relay runs: a renewed certificate is shown
    /// from then on. A link to a file is followed, as a renewal tool
    /// leaves them.
    pub async fn read(certificate: &Path, key: &Path) -> Result<Identity> {
        let files = Files { certificate: certificate.to_path_buf(), key: key.to_path_buf() };
        let read = files.read().await?;
        Ok(Identity { loaded: Loaded::parse(&read, &files)?, files: Some((files, read)) })
    }

    /// A certificate chain (the relay's own first) and its private key.
    pub fn new(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<Identity> {
        Ok(Identity { loaded: Loaded::new(chain, key)?, files: None })
    }

    /// The pin of its key, which a machine may know it by.
    pub fn pin(&self) -> Pin {
        self.loaded.pin
    }

    /// What it shows, and the files to read it again from with what they
    /// held.
    pub(crate) fn into_parts(self) -> (Loaded, Option<(Files, Read)>) {
        (self.loaded, self.files)
    }
}

impl Files {
    /// What they hold now.
    pub async fn read(&self) -> Result<Read> {
        let certificate = super::reread::read_capped(&self.certificate, MAX_FILE)
            .await
            .with_context(|| format!("reading the certificate file {}", self.certificate.display()))?;
        let key = super::reread::read_capped(&self.key, MAX_FILE)
            .await
            .with_context(|| format!("reading the key file {}", self.key.display()))?;
        Ok(Read { certificate, key: Zeroizing::new(key) })
    }
}

/// A certificate chain and its key, ready to show, and the pin of the
/// key.
#[derive(Clone, Debug)]
pub(crate) struct Loaded {
    certified: Arc<CertifiedKey>,
    /// The relay's own certificate, the chain's first.
    own: CertificateDer<'static>,
    pin: Pin,
}

impl Loaded {
    /// What `read` holds, read from `files`. Nothing of what the key file
    /// held is ever said.
    pub fn parse(read: &Read, files: &Files) -> Result<Loaded> {
        let chain = CertificateDer::pem_slice_iter(&read.certificate)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| anyhow::anyhow!("reading the certificate file {}: {e}", files.certificate.display()))?;
        let Ok(key) = PrivateKeyDer::from_pem_slice(&read.key) else {
            bail!("the key file {} holds no private key in PEM", files.key.display());
        };
        Loaded::new(chain, key)
    }

    fn new(chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Result<Loaded> {
        let own = chain.first().context("the certificate file holds no certificate")?.clone();
        let pin = yori_relay_protocol::pin::of(&own)?;
        let provider = rustls::crypto::ring::default_provider();
        let certified = CertifiedKey::from_der(chain, key, &provider).map_err(|e| match e {
            rustls::Error::InconsistentKeys(_) => anyhow::anyhow!("the certificate and the key don't go together"),
            _ => anyhow::anyhow!("the key can't be used: {e}"),
        })?;
        Ok(Loaded { certified: Arc::new(certified), own, pin })
    }

    /// Whether a machine that knows a relay as `known` means this one: its
    /// key has that pin, or its certificate is for that name.
    pub(crate) fn is(&self, known: &KnownAs) -> bool {
        match known {
            KnownAs::Pin(pin) => *pin == self.pin.digest(),
            KnownAs::Name(name) => self.is_for(name),
        }
    }

    fn is_for(&self, name: &str) -> bool {
        let Ok(name) = ServerName::try_from(name) else { return false };
        // It was read as a certificate once already, for its pin.
        let Ok(own) = webpki::EndEntityCert::try_from(&self.own) else { return false };
        own.verify_is_valid_for_subject_name(&name).is_ok()
    }
}
