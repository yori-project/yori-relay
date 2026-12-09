//! Tests only: this build's relay with the daemons people run. A new relay must
//! not break a daemon of a published release before the hosted relay runs it,
//! and once the relay has a repository of its own only it builds that relay, so
//! the check is the relay's. A new machine must as surely reach the relays
//! already deployed, so this build's machine end meets published relays
//! too.
//!
//! The relay depends on nothing of Yori's, so this crate fetches and checks
//! a release, Yori's or the relay's, with code of its own ([`releases`]):
//! the signature with its own copy of the release key, the program and
//! version the signature says, and the build's SHA-256.

pub mod releases;
