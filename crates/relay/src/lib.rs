//! The relay: two machines with no direct path between
//! them each connect to a relay, prove their device keys to it, and it
//! passes the packets of the QUIC connection between them, which it can't
//! read: that connection's TLS runs between the two device keys, end to
//! end, whatever the relay does.
//!
//! This crate is the relay ([`server`]), the relay as a program
//! ([`program`], which `yori-relay` runs, `crates/relay-program`), and, for
//! tests only, the relay's side of them (`by_hand`). The protocol it speaks
//! is `crates/relay-protocol`'s, the one Yori crate it depends on; a
//! machine's end of it is `yori-relay-client`. Nothing but that program
//! and tests depends on this one.
//!
//! A relay keeps nothing once a connection is gone and logs counts only,
//! never a key or an address.

#[cfg(feature = "by-hand")]
pub mod by_hand;
pub mod program;
pub mod server;
