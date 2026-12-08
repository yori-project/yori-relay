//! Certificates made for a test: an authority of its own, and certificates
//! under it for the test relay's name.

use crate::server::Identity;
use rustls::RootCertStore;
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use std::sync::Arc;

/// The name the test relay's certificate is for.
pub const NAME: &str = "localhost";

/// A certificate authority made for a test, and a certificate under it
/// for [`NAME`].
pub struct Certificates {
    pub authority: rcgen::Certificate,
    authority_params: rcgen::CertificateParams,
    authority_key: rcgen::KeyPair,
    pub certificate: rcgen::Certificate,
    pub key: rcgen::KeyPair,
}

impl Certificates {
    pub fn new() -> Certificates {
        let authority_key = rcgen::KeyPair::generate().unwrap();
        let mut authority_params = rcgen::CertificateParams::new(Vec::new()).unwrap();
        authority_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let authority = authority_params.self_signed(&authority_key).unwrap();
        let (certificate, key) = for_the_name(&authority_params, &authority_key);
        Certificates { authority, authority_params, authority_key, certificate, key }
    }

    /// Another certificate for [`NAME`] under this authority, with a key
    /// of its own: what a proxy that reads encrypted traffic shows.
    pub fn another(&self) -> (rcgen::Certificate, rcgen::KeyPair) {
        for_the_name(&self.authority_params, &self.authority_key)
    }

    /// A certificate for [`NAME`] under this authority whose dates are
    /// past, and its key: as an expired one, or one shown to a machine
    /// whose clock is wrong.
    pub fn expired(&self) -> (rcgen::Certificate, rcgen::KeyPair) {
        let issuer = rcgen::Issuer::from_params(&self.authority_params, &self.authority_key);
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::new(vec![NAME.to_string()]).unwrap();
        (params.not_before, params.not_after) = (rcgen::date_time_ymd(2020, 1, 1), rcgen::date_time_ymd(2021, 1, 1));
        (params.signed_by(&key, &issuer).unwrap(), key)
    }

    pub fn identity(&self) -> Identity {
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.serialize_der()));
        Identity::new(vec![self.certificate.der().clone()], key).unwrap()
    }

    /// The roots that vouch for the certificate: the test's authority.
    pub fn roots(&self) -> Arc<RootCertStore> {
        let mut roots = RootCertStore::empty();
        roots.add(self.authority.der().clone()).unwrap();
        Arc::new(roots)
    }
}

impl Default for Certificates {
    fn default() -> Self {
        Certificates::new()
    }
}

/// A certificate for [`NAME`] that the authority made with
/// `authority_params` and `authority_key` vouches for, and its key.
fn for_the_name(
    authority_params: &rcgen::CertificateParams,
    authority_key: &rcgen::KeyPair,
) -> (rcgen::Certificate, rcgen::KeyPair) {
    let issuer = rcgen::Issuer::from_params(authority_params, authority_key);
    let key = rcgen::KeyPair::generate().unwrap();
    let certificate = rcgen::CertificateParams::new(vec![NAME.to_string()]).unwrap().signed_by(&key, &issuer).unwrap();
    (certificate, key)
}
