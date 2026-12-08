//! A relay's pin: the SHA-256 of the public key in its
//! certificate (the certificate's SubjectPublicKeyInfo, as DER), which a
//! relay without a public name is known by. It stays the same when the
//! certificate is made again for the same key. It is written as `sha256:`
//! and 64 hex digits, as a relay's address carries it.

use anyhow::{Context as _, Result, bail};
use rustls::pki_types::CertificateDer;
use sha2::{Digest as _, Sha256};

/// What a pin is written with before its 64 hex digits.
const PREFIX: &str = "sha256:";

/// The SHA-256 of a relay's public key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pin([u8; 32]);

impl Pin {
    /// The pin that is this SHA-256.
    pub fn from_digest(digest: [u8; 32]) -> Pin {
        Pin(digest)
    }

    /// The SHA-256 it is.
    pub fn digest(&self) -> [u8; 32] {
        self.0
    }

    /// A pin as `yori-relay` prints it: `sha256:` and 64 hex digits, in
    /// either case.
    pub fn parse(text: &str) -> Result<Pin> {
        let said = "a relay's pin is `sha256:` and 64 hex digits (`yori-relay` prints it)";
        let hex = text.trim().strip_prefix(PREFIX).context(said)?;
        if hex.len() != 64 || !hex.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            bail!(said);
        }
        let mut pin = [0u8; 32];
        for (byte, digits) in pin.iter_mut().zip(hex.as_bytes().chunks(2)) {
            let digits = std::str::from_utf8(digits).context(said)?;
            *byte = u8::from_str_radix(digits, 16).ok().context(said)?;
        }
        Ok(Pin(pin))
    }
}

impl std::fmt::Display for Pin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(PREFIX)?;
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl std::fmt::Debug for Pin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pin({self})")
    }
}

/// The pin of the key in `certificate`.
pub fn of(certificate: &CertificateDer<'_>) -> Result<Pin> {
    let Ok(parsed) = webpki::EndEntityCert::try_from(certificate) else { bail!("that isn't a certificate") };
    Ok(Pin::from_digest(Sha256::digest(parsed.subject_public_key_info()).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_is_of_the_key_not_the_certificate() {
        let key = rcgen::KeyPair::generate().unwrap();
        let params = |name: &str| rcgen::CertificateParams::new(vec![name.to_string()]).unwrap();
        let first = params("relay.invalid").self_signed(&key).unwrap();
        let again = params("other.invalid").self_signed(&key).unwrap();
        assert_ne!(first.der(), again.der());
        assert_eq!(of(first.der()).unwrap(), of(again.der()).unwrap());
        let other = params("relay.invalid").self_signed(&rcgen::KeyPair::generate().unwrap()).unwrap();
        assert_ne!(of(first.der()).unwrap(), of(other.der()).unwrap());
        assert!(of(&CertificateDer::from(vec![1, 2, 3])).is_err());
    }

    #[test]
    fn a_pin_prints_as_sha256_and_64_hex_digits_and_reads_back() {
        let pin = Pin([0xab; 32]);
        let text = pin.to_string();
        assert_eq!(text, format!("sha256:{}", "ab".repeat(32)));
        assert_eq!(Pin::parse(&text).unwrap(), pin);
        assert_eq!(Pin::parse(&format!("  sha256:{}\n", "AB".repeat(32))).unwrap(), pin);
        for bad in [
            "",
            "sha256:",
            &"ab".repeat(32),
            &format!("sha256:{}", "ab".repeat(31)),
            &format!("sha256:{}", "zz".repeat(32)),
            &format!("sha256:+{}", "a".repeat(63)),
        ] {
            assert!(Pin::parse(bad).is_err(), "{bad}");
        }
    }
}
