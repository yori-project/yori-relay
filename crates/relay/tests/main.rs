//! Every integration test of the relay crate, as one test binary: each
//! file here is a module of it (docs/engineering/testing.md, "One test
//! binary for each crate"). A new file is a new `mod` line here; without
//! it the file isn't built.
//!
//! Every relay here is the crate's own test relay (`yori_relay::by_hand`)
//! or one started the same way, on 127.0.0.1, on ports the OS picks, with
//! a certificate made for the test, reached by connections driven by hand,
//! frame by frame; nothing reaches past this machine.

mod certificate;
mod dial;
mod limits;
mod listen;
mod log;
mod own;
mod proof;
mod refusals;
mod reload;
mod take_over;
mod tcp;
