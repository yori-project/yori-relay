//! What a relay shows now: its certificate, with the TLS
//! each transport speaks for it, built once for each certificate, and the
//! key its QUIC seals retry tokens with, made once for as long as it
//! runs: a machine sent a retry before a renewal answers it after, with a
//! token that must still open. A
//! connection takes what is shown as it arrives and keeps it: its
//! handshake is made with that certificate, and its proof must name that
//! one, whatever is shown by then. A certificate read from files is read
//! again when they change ([`super::super::reread`]), so a renewed one is
//! shown to the connections that arrive from then on without a restart
//! and without touching the ones there. One that can't be used is said
//! in the log, and the one in use stays.

use super::{Files, Loaded, Read};
use crate::server::reread::Watched;
use anyhow::{Context as _, Result, anyhow};
use quinn::crypto::HandshakeTokenKey;
use ring::rand::SecureRandom as _;
use rustls::sign::SingleCertAndKey;
use std::sync::{Arc, RwLock};
use tokio_rustls::TlsAcceptor;
use yori_relay_protocol::major::{SPOKEN, quic_names};
use yori_relay_protocol::pin::Pin;
use yori_relay_protocol::upgrade;

/// What a relay shows a connection, and the TLS of each transport for it.
pub(crate) struct Shown {
    pub loaded: Loaded,
    /// QUIC's, which speaks the relay protocol's majors, newest first, and
    /// settles the name for none in common last.
    pub quic: Arc<quinn::ServerConfig>,
    /// TCP's, which speaks HTTP/1.1's alone.
    pub tcp: TlsAcceptor,
}

impl Shown {
    fn new(loaded: Loaded, tokens: &Arc<dyn HandshakeTokenKey>) -> Result<Arc<Shown>> {
        let quic = quic(tls(&loaded, quic_names(&SPOKEN))?, tokens.clone())?;
        let tcp = TlsAcceptor::from(Arc::new(tls(&loaded, vec![upgrade::ALPN.to_vec()])?));
        Ok(Arc::new(Shown { loaded, quic: Arc::new(quic), tcp }))
    }
}

/// What a relay shows now, and the key its QUIC seals retry tokens with.
pub(crate) struct Showing {
    shown: RwLock<Arc<Shown>>,
    tokens: Arc<dyn HandshakeTokenKey>,
}

impl Showing {
    pub fn new(loaded: Loaded) -> Result<Arc<Showing>> {
        let tokens = token_key()?;
        let shown = RwLock::new(Shown::new(loaded, &tokens)?);
        Ok(Arc::new(Showing { shown, tokens }))
    }

    /// What a connection that arrives now is shown.
    pub fn now(&self) -> Arc<Shown> {
        self.shown.read().unwrap().clone()
    }

    /// The pin of the key it shows now.
    pub fn pin(&self) -> Pin {
        self.now().loaded.pin
    }
}

#[cfg(test)]
impl Shown {
    /// Its key, held by whatever holds it, gone once nothing does.
    pub(crate) fn key(&self) -> std::sync::Weak<rustls::sign::CertifiedKey> {
        Arc::downgrade(&self.loaded.certified)
    }
}

/// The TLS a relay speaks with `loaded`, offering `alpn`: TLS 1.3, no
/// client certificate (a machine proves its key in the protocol), and
/// nothing kept from one connection for the next.
fn tls(loaded: &Loaded, alpn: Vec<Vec<u8>>) -> Result<rustls::ServerConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .context("setting up TLS")?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(loaded.certified.clone())));
    // In the relay's order: the TLS library settles the first of these the
    // other end offered.
    config.alpn_protocols = alpn;
    config.max_early_data_size = 0;
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    Ok(config)
}

/// A new random key for QUIC's retry tokens.
fn token_key() -> Result<Arc<dyn HandshakeTokenKey>> {
    let mut master = [0u8; 64];
    ring::rand::SystemRandom::new().fill(&mut master).map_err(|_| anyhow!("no randomness for QUIC's token key"))?;
    Ok(Arc::new(ring::hkdf::Salt::new(ring::hkdf::HKDF_SHA256, &[]).extract(&master)))
}

/// The QUIC a relay speaks with `tls`: its transport, retry tokens sealed
/// with `tokens`, and no token kept for a later connection to present.
fn quic(tls: rustls::ServerConfig, tokens: Arc<dyn HandshakeTokenKey>) -> Result<quinn::ServerConfig> {
    let crypto = quinn::crypto::rustls::QuicServerConfig::try_from(tls).context("setting up QUIC's TLS")?;
    let mut server = quinn::ServerConfig::new(Arc::new(crypto), tokens);
    server.transport_config(Arc::new(yori_relay_protocol::transport::transport(true)?));
    // A machine that moves to another network comes back on a connection
    // of its own: nothing carries one across networks with the same ids.
    server.migration(false);
    server.validation_token_config({
        let mut tokens = quinn::ValidationTokenConfig::default();
        tokens.sent(0);
        tokens
    });
    Ok(server)
}

/// A relay's certificate files, read again while it runs: what they hold
/// is shown from then on.
pub(crate) struct CertificateFiles {
    pub files: Files,
    pub showing: Arc<Showing>,
    /// The relay's QUIC endpoint, whose own server config is kept to the
    /// certificate shown, so no key it no longer shows stays in memory
    /// for it.
    pub endpoint: quinn::Endpoint,
}

impl Watched for CertificateFiles {
    type Held = Read;
    const NAME: &str = "the certificate files";
    const KEPT: &str = "the certificate shown stays as it was";

    async fn look(&self) -> Result<Read> {
        self.files.read().await
    }

    fn take(&mut self, read: &Read) -> Result<String> {
        let shown = Shown::new(Loaded::parse(read, &self.files)?, &self.showing.tokens)?;
        let (was, pin) = (self.showing.pin(), shown.loaded.pin);
        self.endpoint.set_server_config(Some(quinn::ServerConfig::clone(&shown.quic)));
        *self.showing.shown.write().unwrap() = shown;
        let changed = "the certificate files changed: new connections are shown that certificate";
        // A key of its own is a pin of its own, which machines that know
        // the relay by its pin are to be given again.
        Ok(if pin == was { changed.to_string() } else { format!("{changed}; it has a new key, whose pin is {pin}") })
    }
}
