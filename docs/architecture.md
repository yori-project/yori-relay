# Relay architecture

How a relay runs, from `crates/relay`'s README, and the relay's crates:
what each owns. What a machine and a relay say to each
other is [protocol.md](protocol.md). The words it uses are the
glossary's, [product.md](product.md#vocabulary).

The relay: a server that lets two machines with no direct path between
them connect anyway. Each machine connects to the relay and proves its
device key; the relay then passes the packets of the QUIC connection
between the two, which it can't read. That connection's TLS runs between
the two device keys, end to end, so a relay can drop or delay traffic and
see which keys talk, and nothing more
([relay-threats](threat-model.md)).

| Component | Crate / binary | Owns |
|---|---|---|
| Relay protocol | `crates/relay-protocol` (`yori-relay-protocol`), **Built** (a crate of its own) | What a machine and a relay say to each other (protocol.md: its frames as its own types, the protocol majors a connection settles and how each encodes them, legacy frozen as 0.1.0 spoke it and major 1 in Protocol Buffers generated from its schemas, the capabilities each end lists, the link they travel on, the proof of a device key, a relay's pin, the HTTPS request TLS over TCP starts with). It also holds the handshake both ends open a link and prove a key by, the rules for which keys and signatures count (`key`), a relay's pin, the connection ids both ends make, and the most a relayed packet holds. It depends on no other Yori crate. The relay, a machine's end and the daemon's `yori-net` depend on it. |
| Relay | `crates/relay` (`yori-relay`), run as its own program, `yori-relay` (`crates/relay-program`, `yori-relay-program`), **Built** | Passing packets between machines that can't reach each other, without reading them: the relay (connections over QUIC and over TLS on TCP, who listens for which key, the dials between them, its limits and its counts, its certificate read again when renewed or its own key when given none), speaking `crates/relay-protocol`'s protocol, and the relay as a program (`program`: its arguments, running it, finding its home, its stop on SIGTERM or SIGINT, which tells every connection, and the settings for tests and counts socket of a relay a test started), which `yori-relay` runs; `yori relay` only says where the relay went. `yori-relay` ships in releases of its own (engineering/relay-releases.md), or is built with `cargo build --release --locked -p yori-relay-program`. Nothing depends on it but that program (and tests, for a relay to dial through): the daemon's code and the relay's stay apart, and it is to move to a repository of its own. Putting QUIC over a relay, and choosing between a relay and a direct path, is the daemon's: `yori-net` is handed a relay through its trait. A relay needs no daemon, and no Yori home when it is given a certificate. |
| The relay with released daemons and relays | `crates/relay-end-to-end` (`yori-relay-end-to-end`), tests only | This build's relay, in the test's process, with the `yori daemon` of release 0.1.0 (the oldest supported) and of the latest, fetched and checked with code and a copy of the release key of its own: each dials a listener's key through it, the listener over UDP and TCP and in legacy and major 1, which must hear the dial arrive. And this build's machine end with `yori-relay` 0.1.0, fetched and checked the same way, which it must reach in legacy. It depends on nothing but the relay and the relay protocol (`just check` fails if it does), since it moves with the relay; `just released` runs it, and `just scenarios` runs that. |
