# yori-relay-end-to-end

Tests only: this build's relay with the daemons people run, and this
build's machine end with the relays already deployed.

A new relay must not break a daemon of a published release before the
hosted relay runs it, and once the relay has a repository of its own only
that repository builds the relay, so the check is the relay's. Its test
runs this build's relay in its own process, with a listener there by hand
(`yori_relay::by_hand`), and, for release 0.1.0 (the oldest supported)
and the latest, starts that release's `yori daemon` in a home of its
own, kept off every network service, whose `yori join … --at y1:…` dials the
listener's key through the relay: the listener must hear the dial arrive.
The listener reaches the relay over UDP and over TCP, in legacy and in
major 1, so a released daemon's dial (in legacy) crosses majors too.
Release 0.1.0 is the first of the joint releases; daemons of the 0.4
releases before it were checked once, when the repositories split, and
none runs after that.

A new machine must as surely reach a relay already deployed, so a second
test runs `yori-relay` 0.1.0, the relay's release before protocol majors,
in a home of its own on loopback, and reaches it by hand with this
build's machine end (`tests/released_relay.rs`): offering every major it
speaks, it settles legacy over UDP and TCP, proves its key, dials, passes
packets and takes a place over; offering major 1 alone, it is told over
TCP that the relay speaks only legacy.

## Its own check of a release

The relay depends on nothing of Yori's, so this crate fetches and checks a
release, Yori's joint one or the relay's own, with code of its own
(`src/releases.rs`), as `yori-release` does: the signed list's signature
with its own copy of the release key (`release.pub`, which a new release
key replaces too; both kinds of release are signed with it), the program
(`yori` or `yori-relay`) and version the signature says, and the build's
SHA-256; the latest resolved once by its signature's version. It keeps
what it fetches in
`${XDG_CACHE_HOME:-~/.cache}/yori-relay/daemon-releases/<version>/`, or
`relay-releases/` for the relay's, each file renamed into place once it
checks.

## Running it

It fetches, so it is ignored by `cargo test` and run by `just released`,
and so the soak. Where no
Yori release runs (any system but Linux on x86_64 or aarch64 and macOS on
Apple silicon) it is ignored, saying why.

```sh
just released
```

The check's own unit tests (`src/releases/tests.rs`: a list signed by the
key read; another key, version or program, or a changed list, refused; a
relay release fetched from the relay's repository) run with every other
test.
