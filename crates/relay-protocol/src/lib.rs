//! The relay protocol: two
//! machines with no direct path between them each connect to a relay,
//! prove their device keys to it, and it passes the packets of the QUIC
//! connection between them, which it can't read.
//!
//! This crate owns what both ends of that protocol share ([`frame`], the
//! [`link`] frames travel on, the [`proof`] of a device key, the
//! [`take_over`] of a connection from a new network, a relay's [`pin`],
//! the QUIC [`transport`] between a machine and a relay and the HTTPS
//! request TLS over TCP starts with, [`upgrade`];
//! protocol.md), the [`handshake`] both ends open a
//! link and prove a key by, which [`key`]s and signatures count, and the
//! [`connection_ids`] both ends make. It depends on no other Yori crate.
//! A machine's end of it is
//! `yori-relay-client`, and the relay itself is `crates/relay`; both
//! depend on this crate, and nothing here knows of either.

pub mod connection_ids;
pub mod frame;
pub mod handshake;
pub mod key;
pub mod link;
pub mod pin;
pub mod proof;
pub mod take_over;
pub mod transport;
pub mod upgrade;

pub use pin::Pin;
