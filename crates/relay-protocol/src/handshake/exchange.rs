//! A machine proving its device key to a relay on a link just opened: the
//! relay's challenge, the machine's proof (and, for a take-over, its proof of
//! the place's secret), then the relay's word on it. Frames carry no
//! version: what each end can do besides its major is in the capabilities
//! the challenge and the proof list ([`crate::capabilities`]).
//! Between the challenge and the relay's word, a frame of a kind this build
//! doesn't know is passed over, as it is once connected. Nothing here waits on
//! a clock.

use crate::capabilities::Capabilities;
use crate::frame::{DialId, FromRelay, Refused, ToRelay, kept_for};
use crate::key::Signer;
use crate::link::{Received, Receiver, Sender};
use crate::proof::{self, Exported, KnownAs};
use crate::take_over::Secret;
use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;

/// What a relay opens a connection with.
pub struct Challenge {
    /// What the proof must sign, for this connection alone.
    pub nonce: [u8; 32],
    /// What the relay can do, within their bounds.
    pub capabilities: Capabilities,
}

/// A take-over to make with a proof: the secret it proves, and its number
/// ([`crate::take_over::Claim`]).
#[derive(Clone, Copy)]
pub struct TakingOver {
    pub secret: Secret,
    pub number: u32,
}

/// What a proof is made with besides the key: the relay as the machine
/// knows it, what the TLS session exported, and the place it takes over,
/// if any.
#[derive(Clone, Copy)]
pub struct Proving<'a> {
    pub relay: &'a KnownAs,
    pub exported: &'a Exported,
    pub takes_over: Option<TakingOver>,
}

/// What a relay that took a connection's proof said, and what came before
/// it.
pub struct ProofTaken {
    /// Where the relay sees this machine.
    pub address: SocketAddr,
    /// The connection's secret.
    pub secret: Secret,
    /// How long the relay keeps the place once its holder went quiet, as
    /// a machine takes what it said.
    pub keeps_place: Duration,
    /// The packets read before the relay's word.
    pub ahead: Vec<(DialId, Bytes)>,
}

/// Why a relay didn't take a proof.
pub enum Untaken {
    /// It said why.
    Refused(Refused),
    /// It broke the protocol, as said.
    Broke(&'static str),
}

/// The relay's challenge, the first thing it says.
pub async fn challenge(receiver: &mut Receiver<FromRelay>) -> Result<Challenge, Untaken> {
    match receiver.next().await {
        Ok(Received::Control(FromRelay::Challenge { capabilities, .. })) if !capabilities.within_bounds() => {
            Err(Untaken::Broke("its challenge listed capabilities past their bounds"))
        }
        Ok(Received::Control(FromRelay::Challenge { nonce, capabilities })) => Ok(Challenge { nonce, capabilities }),
        _ => Err(Untaken::Broke("it didn't start with a challenge")),
    }
}

/// Answer `challenge` with `key`'s proof ([`proof`]).
pub fn prove(sender: &Sender<ToRelay>, key: &impl Signer, challenge: &Challenge, proving: &Proving<'_>) {
    sender.control(proof(key, challenge, proving));
}

/// `key`'s answer to `challenge`, made as `proving` says: for the relay as
/// the machine knows it, bound to what the TLS session exported, with the
/// claim of the place it takes over when there is one. It lists no
/// capabilities: the registry has none yet.
pub fn proof(key: &impl Signer, challenge: &Challenge, proving: &Proving<'_>) -> ToRelay {
    let Proving { relay, exported, takes_over } = *proving;
    let signature = proof::sign(key, &proof::Challenged { nonce: &challenge.nonce, relay, exported });
    let takes_over = takes_over.map(|taking| taking.secret.claim(taking.number, exported));
    let (key, relay) = (*key.key().as_bytes(), relay.clone());
    ToRelay::Prove { key, relay, signature, takes_over, capabilities: Capabilities::default() }
}

/// The relay's answer to a proof, once it comes; a frame of a kind this
/// build doesn't know is passed over. A place taken over passes its
/// dials' packets to the new connection from the moment it is that
/// connection's, in datagrams, which never wait for the `Proved` said
/// before them on the stream: what comes ahead of it is kept, up to
/// `ahead_most` packets.
pub async fn proof_taken(receiver: &mut Receiver<FromRelay>, ahead_most: usize) -> Result<ProofTaken, Untaken> {
    let mut ahead = Vec::new();
    loop {
        match receiver.next().await {
            Ok(Received::Control(FromRelay::Proved { address, secret, keeps_place })) => {
                return Ok(ProofTaken { address, secret, keeps_place: kept_for(keeps_place), ahead });
            }
            Ok(Received::Control(FromRelay::Refused(why))) => return Err(Untaken::Refused(why)),
            Ok(Received::Packet(dial, packet, _)) if ahead.len() < ahead_most => ahead.push((dial, packet)),
            Ok(Received::Packet(..) | Received::Unknown { .. }) => {}
            Ok(Received::Control(_)) | Err(_) => {
                return Err(Untaken::Broke("it hung up before taking this machine's proof of its key"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capabilities::{LONGEST, MOST};
    use crate::link::{self, Link};
    use crate::major::Major;

    /// What the machine makes of a relay's challenge listing `names`.
    async fn challenged_listing(names: Vec<String>) -> Result<Challenge, Untaken> {
        let (machine, relay) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(machine);
        let mut machine: Link<ToRelay, FromRelay> = link::over(read, write, None, Major::One);
        let (read, write) = tokio::io::split(relay);
        let relay: Link<FromRelay, ToRelay> = link::over(read, write, None, Major::One);
        relay.sender.control(FromRelay::Challenge { nonce: [1; 32], capabilities: Capabilities::read(names) });
        challenge(&mut machine.receiver).await
    }

    #[tokio::test]
    async fn a_challenge_listing_capabilities_past_their_bounds_breaks_the_protocol() {
        let most: Vec<String> = (0..MOST).map(|i| format!("{i:x>LONGEST$}")).collect();
        let taken = challenged_listing(most.clone()).await;
        assert!(taken.is_ok_and(|challenge| challenge.capabilities.names() == most));
        for past in [vec!["x".repeat(LONGEST + 1)], (0..=MOST).map(|i| i.to_string()).collect()] {
            let Err(Untaken::Broke(why)) = challenged_listing(past).await else { panic!("taken") };
            assert!(why.contains("past their bounds"), "{why}");
        }
    }
}
