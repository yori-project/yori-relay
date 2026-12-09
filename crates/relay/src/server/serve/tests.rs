//! Connections driven by hand, frame by frame ([`crate::by_hand`]),
//! against a relay on loopback: what a machine's end would never send,
//! and what the relay does about it; and arrivals asked of a relay
//! directly, from addresses no loopback has. Every relay here listens on
//! 127.0.0.1 on a port the OS picks, with a certificate made for the
//! test, and nothing reaches past this machine.

mod arrivals;
mod dials;
mod ending;
mod grace;
mod handshake;
mod majors;
mod place;
mod proof;
mod quiet;
mod raw_quic;
mod renewal;
mod take_over;
mod unknown;
