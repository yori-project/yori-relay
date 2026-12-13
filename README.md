# yori-relay

Yori runs terminals that keep going on every machine and lets people
share them, one driver per terminal. This repository is its **relay**: a
server that passes encrypted packets between machines that can't reach
each other, and never sees what they say.

Each machine connects to a relay and proves its device key. The relay
then passes the packets of a QUIC connection between two machines, and
that connection's TLS runs end to end between their two device keys, so
a relay can drop or delay traffic but can't read, change or make it up.
Who may connect to a machine is that machine's daemon's to decide, never
the relay's. Yori hosts one relay, and anyone can run their own. A relay
needs no daemon and no other part of Yori.

The daemon each machine runs and the desktop app are built in
repositories of their own, `yori-daemon` and `yori`.

## What it ships

- **`yori-relay`, the program**, in each of this repository's releases:
  static builds for Linux on x86_64 and aarch64, and a build for Apple
  silicon Macs, with their SHA-256s in `SHA256SUMS` and that list signed
  with the release key. [Releases](docs/engineering/releases.md) says
  which files a release holds and how to check one.
- **`ghcr.io/yori-project/yori-relay`, the container image**, built from
  each published release's verified static Linux builds (`linux/amd64`,
  `linux/arm64`, `FROM scratch`, non-root UID `65532`, `YORI_HOME=/data`).
- **`yori-relay-protocol`, the crate**, on crates.io: what a machine and a
  relay say to each other (its frames, the link they travel on, the proof
  of a device key, a relay's pin). A machine's end of the relay is built
  on it. [The relay protocol](docs/protocol.md) is the contract it holds.

## Running a relay

Take a release's build for your system and check it, or build it here:

```sh
cargo build --release --locked -p yori-relay-program   # target/release/yori-relay
yori-relay --pin                                      # makes its own key, and prints the pin machines are given
yori-relay                                            # runs in the foreground, on port 443 over UDP and TCP
```

Its certificate, its limits, its log and how it stops are in
[the relay's README](crates/relay/README.md#running-a-relay). Given no
certificate, it keeps its own key in its Yori home: `YORI_HOME`, else
`~/.yori`.

## Building and checking

The Rust toolchain is pinned (`rust-toolchain.toml`), and rustup fetches
it. You also need just, cargo-deny, cargo-nextest and the relay
protocol's schema tool, yori-schema, at their pinned versions:
`cargo install --locked cargo-deny@0.20.2 cargo-nextest@0.9.151 just@1.45.0 yori-schema@0.1.1`.
sccache and cargo-sweep are recommended (`cargo install --locked sccache
cargo-sweep@0.8.0`). The static builds use the pinned Zig as their C
compiler, which `just zig` installs into `~/.cache/yori/zig` the first
time.

```sh
just build          # debug build
just test           # unit and integration tests
just quick          # while working: fmt, clippy and tests for the crates changed since main
just check          # once before merging: fmt check, clippy, tests, cargo deny, what each crate may reach, the schema check
just protos         # the code generated from the protocol's schemas, after a change to them
just released       # this build's relay with daemons of published releases, and its machine end with released relays, fetched
just server-builds  # the static Linux builds of yori-relay
```

`just` alone lists every recipe. What runs when, and how tests share the
machine, is [testing](docs/engineering/testing.md); the relay's own tests
are [testing the relay](docs/engineering/relay-testing.md).

## Docs

[docs/README.md](docs/README.md) maps them: what the relay is and how it
runs, the protocol, the threats to a relay, the roadmap, the decisions,
and the engineering standards. Agents start with [AGENTS.md](AGENTS.md).
The project's contributing guide and security policy are shown on every
one of its repositories: report a security problem privately, never in an
issue.

## Licence

`MIT OR Apache-2.0`, at your choice: [LICENSE-MIT](LICENSE-MIT) and
[LICENSE-APACHE](LICENSE-APACHE). What a build ships of others' work is
in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
