//! How a machine opens a link to a relay and proves its key on it, the
//! sequence both ends must agree on: the check of
//! the relay's certificate ([`check`]), the link over QUIC ([`quic`]) or
//! over TLS on TCP ([`tcp`]), and the proof ([`exchange`]). Each step takes
//! what the caller opened and returns what happened: when to give up, and
//! what a failure means for reaching the relay, are the caller's. A
//! machine's end (`yori-relay-client`) and the relay's own tests both
//! open links this way.

pub mod check;
pub mod exchange;
pub mod quic;
pub mod tcp;
