//! Every integration test of `yori-relay`, as one test binary: each file
//! here is a module of it (docs/engineering/testing.md, "One test binary
//! for each crate"). A new file is a new `mod` line here; without it the
//! file isn't built.
//!
//! Each runs the built program (`CARGO_BIN_EXE_yori-relay`) with an
//! environment of the test's own and nothing else, listening on 127.0.0.1
//! at a port the OS picks, and reaches it as a machine would, frame by
//! frame (`yori_relay::by_hand`); it is killed when the test ends.

mod arguments;
mod counts;
mod own_key;
mod relaying;
mod settings;
mod stop;
mod support;
mod version;
