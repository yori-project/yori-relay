//! A device key made for a test, which signs as a machine's does: the
//! relay's tests prove keys with it, and never with a machine's own key
//! type, which the relay knows nothing of.

use ed25519_dalek::{Signer as _, SigningKey};
use ring::rand::{SecureRandom as _, SystemRandom};
use yori_relay_protocol::key::{Key, SIGNATURE, Signer};

/// A new Ed25519 key, from the OS's random numbers.
#[derive(Clone)]
pub struct TestSigner(SigningKey);

impl TestSigner {
    pub fn generate() -> TestSigner {
        let mut seed = [0u8; 32];
        SystemRandom::new().fill(&mut seed).unwrap();
        TestSigner(SigningKey::from_bytes(&seed))
    }
}

impl Signer for TestSigner {
    fn key(&self) -> Key {
        Key::from_bytes(self.0.verifying_key().to_bytes()).expect("a generated key is a valid one")
    }

    fn sign(&self, message: &[u8]) -> [u8; SIGNATURE] {
        self.0.sign(message).to_bytes()
    }
}
