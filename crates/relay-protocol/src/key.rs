//! A device's key as the relay protocol knows it: the
//! Ed25519 public key a machine proves it holds, and what proves it. The
//! rules for which keys and signatures count live here alone: a daemon's
//! own key type checks through them.

use anyhow::{Result, bail};
use ed25519_dalek::{Signature, VerifyingKey};

/// The bytes of an Ed25519 signature.
pub const SIGNATURE: usize = ed25519_dalek::SIGNATURE_LENGTH;

/// A device's public key: always a valid Ed25519 key. It never prints
/// what it is, so nothing that logs one shows a key.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key([u8; 32]);

impl Key {
    /// `bytes`, if they are an Ed25519 public key: a point on the curve,
    /// and not a weak one (of small order), which anyone could sign for.
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Key> {
        match VerifyingKey::from_bytes(&bytes) {
            Ok(key) if !key.is_weak() => Ok(Key(bytes)),
            _ => bail!("that isn't an Ed25519 public key"),
        }
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Whether `signature` is this key's over `message`. Strict: no
    /// signature that another key or message could share.
    pub fn signed(&self, message: &[u8], signature: &[u8; SIGNATURE]) -> bool {
        VerifyingKey::from_bytes(&self.0)
            .is_ok_and(|key| key.verify_strict(message, &Signature::from_bytes(signature)).is_ok())
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

/// What proves a device key: its public half, and signatures made with
/// its private half, which never leaves whoever holds it.
pub trait Signer {
    fn key(&self) -> Key;
    fn sign(&self, message: &[u8]) -> [u8; SIGNATURE];
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer as _, SigningKey};

    fn signing() -> SigningKey {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).unwrap();
        SigningKey::from_bytes(&seed)
    }

    #[test]
    fn a_key_is_a_point_that_is_not_weak() {
        let good = signing().verifying_key().to_bytes();
        assert!(Key::from_bytes(good).is_ok());
        // The identity point, of small order: anyone could sign for it.
        let mut weak = [0u8; 32];
        weak[0] = 1;
        assert!(Key::from_bytes(weak).is_err());
        // No point at all: no x on the curve has y = 2.
        let mut no_point = [0u8; 32];
        no_point[0] = 2;
        assert!(Key::from_bytes(no_point).is_err());
    }

    #[test]
    fn only_its_own_signature_over_the_message_counts() {
        let (one, other) = (signing(), signing());
        let key = Key::from_bytes(one.verifying_key().to_bytes()).unwrap();
        let signature = one.sign(b"message").to_bytes();
        assert!(key.signed(b"message", &signature));
        assert!(!key.signed(b"another", &signature));
        assert!(!key.signed(b"message", &other.sign(b"message").to_bytes()));
    }

    #[test]
    fn a_signature_whose_scalar_is_not_reduced_is_refused() {
        // The same signature with the group's order added to S: the same
        // point, written another way, which a strict check never takes.
        let one = signing();
        let key = Key::from_bytes(one.verifying_key().to_bytes()).unwrap();
        let mut signature = one.sign(b"message").to_bytes();
        let order: [u8; 32] = [
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0,
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10,
        ];
        let mut carry = 0u16;
        for (s, l) in signature[32..].iter_mut().zip(order) {
            let sum = u16::from(*s) + u16::from(l) + carry;
            *s = sum as u8;
            carry = sum >> 8;
        }
        assert!(!key.signed(b"message", &signature));
    }

    #[test]
    fn it_never_prints_the_key() {
        let key = Key::from_bytes(signing().verifying_key().to_bytes()).unwrap();
        assert_eq!(format!("{key:?}"), "Key(…)");
    }
}
