# yori-relay-end-to-end

Tests only: this build's relay with the daemons people run.

A new relay must not break a daemon of a published release before the
hosted relay runs it, and once the relay has a repository of its own only
that repository builds the relay, so the check is the relay's. Its test
runs this build's relay in its own process, with a listener there by hand
(`yori_relay::by_hand`), and, for release 0.1.0 (the oldest supported)
and the latest, starts that release's `yori daemon` in a home of its
own, kept off every network service, whose `yori join … --at y1:…` dials the
listener's key through the relay: the listener must hear the dial arrive.
Release 0.1.0 is the first of the joint releases; daemons of the 0.4
releases before it were checked once, when the repositories split, and
none runs after that.

## Its own check of a release

The relay depends on nothing of Yori's, so this crate fetches and checks a
release with code of its own (`src/releases.rs`), as `yori-release` does: the
signed list's signature with its own copy of the release key
(`release.pub`, which a new release key replaces too), the program and version the
signature says, and the build's SHA-256; the latest resolved once by its
signature's version. It keeps what it fetches in
`${XDG_CACHE_HOME:-~/.cache}/yori-relay/daemon-releases/<version>/`, each
file renamed into place once it checks.

## Running it

It fetches, so it is ignored by `cargo test` and run by `just released`,
and so the soak. Where no
Yori release runs (any system but Linux on x86_64 or aarch64 and macOS on
Apple silicon) it is ignored, saying why.

```sh
just released
```

The check's own unit tests (`src/releases/tests.rs`: a list signed by the
key read; another key, version or program, or a changed list, refused) run
with every other test.
