//! Taking over a connection to a relay from a new network. A relay never
//! carries a connection to another address (its QUIC migration is off), so a
//! machine whose own addresses change makes a new connection from where it is
//! now. With it, it takes over the old one: the relay hands that connection's
//! listening and every dial on it to the new one and closes the old, and the
//! connections through the relay go on.
//!
//! The relay gives each connection a [`Secret`] once it has proved its key
//! ([`crate::frame::FromRelay::Proved`]). It is 32 random bytes, known only
//! to that relay and the machine, and never sent again: a take-over
//! carries a [`Proof`] of it instead, an HMAC-SHA256 under the secret over
//! the bytes the new connection's TLS session exports. So a proof counts
//! only on the connection it was made for, to the relay whose certificate
//! the machine checked there, and only with that connection's key proved
//! beside it ([`crate::proof`]); and a secret names the one relay that
//! drew it, which knows no other relay's.

use crate::proof::Exported;
use ring::hmac;
use serde::{Deserialize, Serialize};

/// How many bytes a secret is, and a proof.
pub const SIZE: usize = 32;

/// What every proof is made over, before the session's exported bytes.
const LABEL: &[u8] = b"yori relay take over 1\0";

/// What a place's name is made from, before the secret.
const PLACE_LABEL: &[u8] = b"yori relay place 1\0";

/// A connection's secret at its relay: what proves a later connection is
/// the same machine's, from wherever it is now.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secret([u8; SIZE]);

/// What a take-over says of the place it takes: the place's name, the
/// proof of a secret the place has, and the take-over's number. The name
/// lets a relay find the one place it means at once, and check one proof. A connection numbers its
/// take-overs from 1, one more each time, and a relay takes a place over
/// only for a number higher than the one that gave it its holder: so a
/// take-over this machine gave up on, whose proof reaches the relay late,
/// never takes the place from the one it made next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    pub place: Place,
    pub proof: Proof,
    pub number: u32,
}

/// A place's name at its relay, as one of its secrets gives it: SHA-256
/// over a label and the secret, which tells nothing of the secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Place([u8; SIZE]);

/// A take-over's proof that it holds a connection's [`Secret`], made for
/// the connection it is sent on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof([u8; SIZE]);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Secret {
    /// A new secret, from the OS's random numbers.
    pub fn new() -> anyhow::Result<Secret> {
        let mut secret = [0u8; SIZE];
        getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("the OS gave no random numbers for a secret: {e}"))?;
        Ok(Secret(secret))
    }

    /// The proof of this secret for the connection whose TLS session
    /// exported `exported`.
    pub fn proof(&self, exported: &Exported) -> Proof {
        let tag = hmac::sign(&self.key(), &message(exported));
        Proof(tag.as_ref().try_into().expect("HMAC-SHA256 is 32 bytes"))
    }

    /// The claim of the take-over numbered `number` that proves this
    /// secret on the connection whose TLS session exported `exported`.
    pub fn claim(&self, number: u32, exported: &Exported) -> Claim {
        Claim { place: self.place(), proof: self.proof(exported), number }
    }

    /// The name of the place this secret takes over.
    pub fn place(&self) -> Place {
        let named = ring::digest::digest(&ring::digest::SHA256, &[PLACE_LABEL, &self.0].concat());
        Place(named.as_ref().try_into().expect("SHA-256 is 32 bytes"))
    }

    /// Whether `proof` is this secret's for the connection that exported
    /// `exported`. Compared in constant time.
    pub fn proved_by(&self, proof: &Proof, exported: &Exported) -> bool {
        hmac::verify(&self.key(), &message(exported), &proof.0).is_ok()
    }

    fn key(&self) -> hmac::Key {
        hmac::Key::new(hmac::HMAC_SHA256, &self.0)
    }
}

fn message(exported: &Exported) -> Vec<u8> {
    [LABEL, exported.expose()].concat()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proof::EXPORTED;

    #[test]
    fn a_proof_counts_only_for_its_secret_and_its_session() {
        let (secret, exported) = (Secret::new().unwrap(), Exported::new([7u8; EXPORTED]));
        let proof = secret.proof(&exported);
        assert!(secret.proved_by(&proof, &exported));
        // Another session, another secret, a changed proof.
        assert!(!secret.proved_by(&proof, &Exported::new([8u8; EXPORTED])));
        assert!(!Secret::new().unwrap().proved_by(&proof, &exported));
        let mut changed = proof;
        changed.0[0] ^= 1;
        assert!(!secret.proved_by(&changed, &exported));
    }

    #[test]
    fn two_secrets_differ_and_neither_is_shown() {
        let secret = Secret::new().unwrap();
        assert_ne!(secret, Secret::new().unwrap());
        assert_eq!(format!("{secret:?}"), "Secret(…)");
    }
}
