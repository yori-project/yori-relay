//! Proving a device key to a relay:
//! the relay sends a random challenge, and the machine signs it together
//! with the relay as it checked it (its name, or its pin) and bytes
//! exported from the TLS session the two are speaking in, over QUIC and
//! over TCP alike.
//!
//! The challenge makes a proof good for one connection only, the exported
//! bytes for one TLS session only, and the relay's name or pin for one
//! relay only: a relay can't pass on another's challenge and use the
//! answer there. So a proof crosses nothing that ends the TLS: a proxy
//! that reads encrypted traffic gets no proof it can use, and a relay is
//! reached only by TLS that it ends itself.
//!
//! Nothing else a device key signs starts with [`LABEL`], so a relay
//! can't have a machine sign something that means anything elsewhere.

use crate::key::{Key, SIGNATURE, Signer};
use serde::{Deserialize, Serialize};

/// The label the TLS session's keying material is exported under (RFC
/// 8446, 7.5), with no context.
pub const EXPORT_LABEL: &[u8] = b"EXPORTER-yori-relay-key-proof";

/// The bytes exported from a session, and of a challenge.
pub const EXPORTED: usize = 32;

/// Bytes a TLS session exported for a proof (RFC 8446, 7.5). Its `Debug`
/// and `Display` print `[secret]`: only [`Exported::expose`] gives them
/// out.
#[derive(Clone, PartialEq, Eq)]
pub struct Exported([u8; EXPORTED]);

impl Exported {
    pub fn new(bytes: [u8; EXPORTED]) -> Exported {
        Exported(bytes)
    }

    /// The bytes. Never format them.
    pub fn expose(&self) -> &[u8; EXPORTED] {
        &self.0
    }
}

impl std::fmt::Debug for Exported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[secret]")
    }
}

impl std::fmt::Display for Exported {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[secret]")
    }
}

/// What every signed proof starts with.
const LABEL: &[u8] = b"yori relay key proof 2\0";

/// How a machine knows the relay it proves a key to, as it checked the
/// relay's certificate. A relay takes a proof only for
/// itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KnownAs {
    /// By a name its certificate is for, which trusted roots vouch for.
    Name(String),
    /// By the pin of its key ([`crate::pin`]).
    Pin([u8; 32]),
}

/// What a proof answers: the relay's challenge, on a connection to the
/// relay known as `relay`, whose TLS session exported `exported`.
#[derive(Clone, Copy)]
pub struct Challenged<'a> {
    pub nonce: &'a [u8; EXPORTED],
    pub relay: &'a KnownAs,
    pub exported: &'a Exported,
}

/// A relay's challenge: 32 bytes from the OS's random numbers.
pub fn challenge() -> anyhow::Result<[u8; EXPORTED]> {
    let mut nonce = [0u8; EXPORTED];
    getrandom::fill(&mut nonce).map_err(|e| anyhow::anyhow!("the OS gave no random numbers for a challenge: {e}"))?;
    Ok(nonce)
}

/// `key`'s proof for `challenged`.
pub fn sign(key: &impl Signer, challenged: &Challenged<'_>) -> Vec<u8> {
    key.sign(&message(challenged)).to_vec()
}

/// The key a proof proves, if it does: `key` is an Ed25519 key and
/// `signature` is its own over `challenged`. Whether `challenged.relay`
/// is this relay is the relay's to check.
pub fn proved(key: [u8; 32], signature: &[u8], challenged: &Challenged<'_>) -> Option<Key> {
    let key = Key::from_bytes(key).ok()?;
    let signature: &[u8; SIGNATURE] = signature.try_into().ok()?;
    key.signed(&message(challenged), signature).then_some(key)
}

/// What a machine signs: the label, the relay's challenge, the relay as
/// the machine knows it, then the bytes exported from the session. The
/// relay is tagged, and a name carries its length, so no two different
/// `challenged` are ever the same bytes.
fn message(challenged: &Challenged<'_>) -> Vec<u8> {
    let mut message = [LABEL, challenged.nonce].concat();
    match challenged.relay {
        KnownAs::Name(name) => {
            message.push(b'n');
            message.extend_from_slice(&(name.len() as u64).to_be_bytes());
            message.extend_from_slice(name.as_bytes());
        }
        KnownAs::Pin(pin) => {
            message.push(b'p');
            message.extend_from_slice(pin);
        }
    }
    message.extend_from_slice(challenged.exported.expose());
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    /// A key made for the test, signing as a machine does.
    struct Signing(SigningKey);

    impl Signing {
        fn generate() -> Signing {
            let mut seed = [0u8; 32];
            getrandom::fill(&mut seed).unwrap();
            Signing(SigningKey::from_bytes(&seed))
        }
    }

    impl Signer for Signing {
        fn key(&self) -> Key {
            Key::from_bytes(self.0.verifying_key().to_bytes()).unwrap()
        }

        fn sign(&self, message: &[u8]) -> [u8; SIGNATURE] {
            ed25519_dalek::Signer::sign(&self.0, message).to_bytes()
        }
    }

    #[test]
    fn a_proof_is_good_only_for_its_key_challenge_relay_and_session() {
        let key = Signing::generate();
        let (nonce, exported) = (challenge().unwrap(), Exported::new([7; EXPORTED]));
        let relay = KnownAs::Name("relay.example.org".into());
        let challenged = Challenged { nonce: &nonce, relay: &relay, exported: &exported };
        let signature = sign(&key, &challenged);
        let public = *key.key().as_bytes();
        assert_eq!(proved(public, &signature, &challenged), Some(key.key()));

        // Another session, challenge, relay or key; a cut signature.
        let other_session = Exported::new([8; EXPORTED]);
        assert_eq!(proved(public, &signature, &Challenged { exported: &other_session, ..challenged }), None);
        assert_eq!(proved(public, &signature, &Challenged { nonce: &challenge().unwrap(), ..challenged }), None);
        for other_relay in [KnownAs::Name("relay.example.net".into()), KnownAs::Pin([7; 32])] {
            assert_eq!(proved(public, &signature, &Challenged { relay: &other_relay, ..challenged }), None);
        }
        let other = *Signing::generate().key().as_bytes();
        assert_eq!(proved(other, &signature, &challenged), None);
        assert_eq!(proved(public, &signature[..63], &challenged), None);
        assert_eq!(proved(public, &[], &challenged), None);
        // Bytes that are no key at all.
        assert_eq!(proved([0; 32], &signature, &challenged), None);
    }

    /// What a proof signs, as release 0.4.38 made it: a relay of one
    /// release checks the proofs of machines of another, so
    /// these bytes never change.
    #[test]
    fn a_proof_signs_the_bytes_releases_before_signed() {
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let (nonce, exported) = ([1; EXPORTED], Exported::new([2; EXPORTED]));
        let named = KnownAs::Name("relay.example.org".into());
        let pinned = KnownAs::Pin([3; 32]);
        let signed: Vec<String> = [named, pinned]
            .iter()
            .map(|relay| hex(&message(&Challenged { nonce: &nonce, relay, exported: &exported })))
            .collect();
        let named = "796f72692072656c6179206b65792070726f6f6620320001010101010101010101010101010101010101010101010101010101010101016e000000000000001172656c61792e6578616d706c652e6f72670202020202020202020202020202020202020202020202020202020202020202";
        let pinned = "796f72692072656c6179206b65792070726f6f6620320001010101010101010101010101010101010101010101010101010101010101017003030303030303030303030303030303030303030303030303030303030303030202020202020202020202020202020202020202020202020202020202020202";
        assert_eq!(signed, [named, pinned]);
    }

    #[test]
    fn no_name_reads_as_another_name_or_a_pin() {
        let (nonce, exported) = ([1; EXPORTED], Exported::new([b'a'; EXPORTED]));
        let bytes = |relay: &KnownAs| message(&Challenged { nonce: &nonce, relay, exported: &exported });
        let names = [KnownAs::Name("ab".into()), KnownAs::Name("a".into()), KnownAs::Name(String::new())];
        let pin = KnownAs::Pin([b'a'; 32]);
        let all: Vec<Vec<u8>> = names.iter().chain([&pin]).map(bytes).collect();
        for (i, one) in all.iter().enumerate() {
            assert!(all[i + 1..].iter().all(|other| other != one), "{i}");
        }
    }

    #[test]
    fn two_challenges_differ() {
        assert_ne!(challenge().unwrap(), challenge().unwrap());
    }
}
