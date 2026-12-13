<div align="center">

<a href="https://yori-project.github.io">
  <img src="https://raw.githubusercontent.com/yori-project/yori/main/crates/app/assets/icons/yori.svg" width="72" height="72" alt="Yori" />
</a>

<h1>yori-relay</h1>

<p><strong>Zero-knowledge QUIC packet relay for Yori machines behind NAT or firewalls.</strong></p>

<p>
  <a href="https://yori-project.github.io">Website</a> ·
  <a href="https://github.com/yori-project/yori-relay/releases/latest">Releases</a> ·
  <a href="docs/README.md">Docs</a> ·
  <a href="docs/threat-model.md">Threat Model</a> ·
  <a href="https://github.com/yori-project/yori">Desktop App</a> ·
  <a href="https://github.com/yori-project/yori-daemon">Daemon</a>
</p>

<p>
  <a href="https://github.com/yori-project/yori-relay/releases/latest"><img src="https://img.shields.io/github/v/release/yori-project/yori-relay?style=flat-square&color=F2A93B&labelColor=161719" alt="Latest release" /></a>
  <a href="https://crates.io/crates/yori-relay-protocol"><img src="https://img.shields.io/crates/v/yori-relay-protocol?style=flat-square&color=D7F25A&labelColor=161719&label=yori-relay-protocol" alt="yori-relay-protocol on crates.io" /></a>
  <img src="https://img.shields.io/badge/ghcr.io-yori--relay-5AA9FF?style=flat-square&labelColor=161719&logo=docker&logoColor=F2F2EF" alt="GHCR container image" />
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-4CC38A?style=flat-square&labelColor=161719" alt="MIT or Apache-2.0" /></a>
</p>

</div>

---

`yori-relay` is a standalone, zero-knowledge relay server that forwards encrypted QUIC packets between Yori machines that cannot reach each other directly.

### Security Model

- **End-to-end encrypted** — Machines connect to a relay and prove their device key, then establish an inner QUIC + TLS session directly between their two device keys.
- **The relay sees nothing** — A compromised or hostile relay can drop or delay packets, but can never read terminal output, inject keystrokes, forge identities, or approve access.
- **Access stays on your machine** — Authorization is always decided by the target machine's `yori daemon`, never by the relay.
- **Public or self-hosted** — Yori ships with hosted multi-region relays (automatic lowest-latency selection) and lets any machine switch to a self-hosted relay live in **Settings → Machines**. A relay needs no daemon and no other Yori components.

See [docs/threat-model.md](docs/threat-model.md) and [docs/protocol.md](docs/protocol.md) for the full design.

---

## What It Ships

| Artifact | Details |
| :--- | :--- |
| **`yori-relay` binaries** | Static Linux (`x86_64`, `aarch64`) and Apple Silicon macOS binaries with signed `SHA256SUMS` at [Releases](https://github.com/yori-project/yori-relay/releases/latest) |
| **Container image** | `ghcr.io/yori-project/yori-relay` — multi-arch (`linux/amd64`, `linux/arm64`), `FROM scratch`, non-root UID `65532`, `YORI_HOME=/data` |
| **`yori-relay-protocol` crate** | Published on [crates.io](https://crates.io/crates/yori-relay-protocol) — wire framing, device-key proof, and relay pins |

---

## Self-Hosting a Relay

### With Docker

```sh
# Print your relay's pin (generates its key in /data on first run)
docker run --rm -v yori-relay-data:/data ghcr.io/yori-project/yori-relay:latest --pin

# Run on UDP/TCP 443
docker run -d --name yori-relay --restart unless-stopped \
  -p 443:443/udp -p 443:443/tcp \
  -v yori-relay-data:/data \
  ghcr.io/yori-project/yori-relay:latest
```

### From Binary or Source

```sh
cargo build --release --locked -p yori-relay-program   # target/release/yori-relay
yori-relay --pin                                      # creates key in YORI_HOME (~/.yori) and prints its pin
yori-relay                                            # listens on port 443 over UDP and TCP
```

Then paste `<host>:443/<pin>` into **Settings → Machines → Relay** in the Yori desktop app. Certificate options, connection limits, logging, and graceful shutdown are documented in [crates/relay/README.md](crates/relay/README.md#running-a-relay).

---

## Building &amp; Checking

The Rust toolchain is pinned in [`rust-toolchain.toml`](rust-toolchain.toml). Static Linux builds use the pinned Zig compiler (`just zig` installs it into `~/.cache/yori/zig`).

```sh
cargo install --locked cargo-deny@0.20.2 cargo-nextest@0.9.151 just@1.45.0 yori-schema@0.1.1
# Optional:
cargo install --locked sccache cargo-sweep@0.8.0
```

Common recipes (`just` lists all):

```sh
just build          # debug build
just test           # unit and integration tests
just quick          # fmt, clippy and tests for crates changed since main
just check          # full PR gate: fmt, clippy, tests, cargo-deny, schema check
just protos         # regenerate protobuf code after schema edits
just released       # compatibility tests against published daemon & relay releases
just server-builds  # static musl Linux builds of yori-relay
```

---

## Docs, Security &amp; Licence

- **Docs:** [docs/README.md](docs/README.md) · [protocol](docs/protocol.md) · [threat model](docs/threat-model.md) · [releases](docs/engineering/releases.md) · [AGENTS.md](AGENTS.md)
- **Contributing &amp; Security:** [CONTRIBUTING.md](https://github.com/yori-project/.github/blob/main/CONTRIBUTING.md) · [SECURITY.md](https://github.com/yori-project/.github/blob/main/SECURITY.md)
- **Licence:** `MIT OR Apache-2.0` ([LICENSE-MIT](LICENSE-MIT) / [LICENSE-APACHE](LICENSE-APACHE)). Third-party notices are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
