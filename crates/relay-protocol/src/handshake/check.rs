//! How a machine checks the relay it reached: an ordinary
//! web certificate for the relay's name, checked against trusted roots,
//! or a pinned key for a relay without a public name. Either way this
//! only keeps who talks to whom from the network between the machine and
//! its relay: what is relayed is protected by the device keys, inside.

use crate::pin::Pin;
use crate::proof::KnownAs;
use anyhow::{Context as _, Result, bail};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use std::sync::Arc;

/// What a relay's certificate must be.
#[derive(Clone, Debug)]
pub enum Check {
    /// A certificate for the relay's name that the system's trusted roots
    /// vouch for.
    Web,
    /// The same, vouched for by these roots in place of the system's (a
    /// relay under a certificate authority of one's own).
    Roots(Arc<RootCertStore>),
    /// Any certificate holding the key with this pin, whatever its name
    /// and dates.
    Pinned(Pin),
}

/// The TLS a machine speaks to a relay under `check`, offering the
/// application protocol names `alpn` (the relay protocol's majors over
/// QUIC, [`crate::major::quic_names`]; HTTP's over TCP): TLS 1.3, no client
/// certificate (the device key is proved in the protocol,
/// [`crate::proof`]), and nothing kept from one connection for the next.
pub fn tls(check: &Check, alpn: Vec<Vec<u8>>) -> Result<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let versions = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .context("setting up TLS")?;
    let mut config = match check {
        Check::Web => versions.with_root_certificates(system_roots()?).with_no_client_auth(),
        Check::Roots(roots) => versions.with_root_certificates(roots.clone()).with_no_client_auth(),
        Check::Pinned(pin) => {
            let verifier = PinnedKey { pin: *pin, algorithms: provider.signature_verification_algorithms };
            versions.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth()
        }
    };
    config.alpn_protocols = alpn;
    config.resumption = rustls::client::Resumption::disabled();
    config.enable_early_data = false;
    Ok(config)
}

impl KnownAs {
    /// How a proof names the relay `host` whose certificate is checked as
    /// `check` says: by its pin when it is pinned, by its name otherwise.
    pub fn of(check: &Check, host: &str) -> KnownAs {
        match check {
            Check::Pinned(pin) => KnownAs::Pin(pin.digest()),
            Check::Web | Check::Roots(_) => KnownAs::Name(host.to_string()),
        }
    }
}

/// The roots this system trusts for the web.
fn system_roots() -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    if roots.is_empty() {
        bail!("this system has no trusted root certificates to check a relay's certificate against");
    }
    Ok(roots)
}

/// Accepts a relay by the key in its certificate alone, which the relay
/// then proves it holds by signing the handshake.
#[derive(Debug)]
struct PinnedKey {
    pin: Pin,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedKey {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match crate::pin::of(end_entity) {
            Ok(pin) if pin == self.pin => Ok(ServerCertVerified::assertion()),
            Ok(_) => Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure)),
            Err(_) => Err(rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding)),
        }
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        // TLS 1.3 only: never reached.
        Err(rustls::Error::PeerIncompatible(rustls::PeerIncompatible::Tls12NotOffered))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
