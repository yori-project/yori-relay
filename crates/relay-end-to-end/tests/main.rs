//! Every integration test of `yori-relay-end-to-end`, as one test binary:
//! each file here is a module of it (docs/engineering/testing.md, "One test
//! binary for each crate"). A new file is a new `mod` line here; without it
//! the file isn't built.
//!
//! They fetch published releases, Yori's and the relay's own, so they are
//! ignored by `cargo test` and run by `just released`, which `just
//! scenarios` runs.

mod home;
mod released_daemon;
mod released_relay;
