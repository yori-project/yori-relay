# yori-relay-protocol

What a machine and a relay say to each other.
A relay lets two machines with no direct path between them connect: each
connects to it and proves its device key, and it passes the packets of
the QUIC connection between the two, which it can't read
([relay-protocol](../../docs/protocol.md)).

This crate holds the protocol: the frames (`frame`), as this crate's own
types, and how each protocol major encodes them (`frame::Coded`): the
majors this release speaks and how a connection settles one (`major`),
the answer a relay gives when two ends have none in common (`majors`),
what each end says it can do (`capabilities`, the registry's names in
`capability`), legacy, 0.1.0's protocol frozen (`legacy`, private), and
major 1 in Protocol Buffers (`major_one`, private, its generated code in
`major_one/wire`). Then the link frames travel on over
QUIC or over TLS on TCP, in the major its connection settled (`link`), the proof of a device key (`proof`:
for the relay as the machine checked it, in its TLS session), a
relay's pin (`pin`), how QUIC is set up between a
machine and a relay (`transport`), and the HTTPS request TLS over TCP
starts with, how a head is read (`upgrade::head`), and the relay's
answer, which switches it to the frames or says why the relay turned
it away (`upgrade::answer`).

It also holds the handshake both ends agree on (`handshake`): how a
relay's certificate is checked (`check`), opening a link over QUIC on a
caller's endpoint (`quic`) or over TLS on a caller's TCP stream (`tcp`),
and the challenge, proof and the relay's word on it (`exchange`). Each step
returns what happened, raw: when to give up, and what a failure means for
reaching the relay, are the caller's.

And the vocabulary both ends share: a device's key as the protocol knows
it, with the rules for which keys and signatures count and the `Signer`
that proves one (`key`); a relay's pin and how it is written (`pin`); the
connection ids both ends make, which never expire (`connection_ids`); and
the most bytes a relayed packet holds (`frame::MAX_PACKET`). It depends on
no other Yori crate, so the relay needs nothing of the daemon's.

The relay itself is [`crates/relay`](../relay/README.md), and a
machine's end of the protocol is the daemon's `yori-relay-client`; both
depend on this crate, and it knows of neither.

## Changing the protocol

A connection speaks one protocol major, settled as it opens
(protocol.md, "Protocol majors"; D35). Within a major the protocol changes
only by addition, so relays and machines, released apart, each update
whenever they like. What is released is never removed, renumbered or
given another meaning: a field, a kind, a refusal reason, an enum value,
a capability.

- **Legacy** (`src/legacy`) never changes: it is 0.1.0's protocol, held
  to 0.1.0's own bytes (`golden/0.1.0/`), until the release after major 2
  drops it.
- **Major 1** is the schemas in `proto/yori/relay/m1/relay.proto`.
  `yori-schema`, the published schema tool, installed at the version
  `just/relay.just` pins (`cargo install --locked yori-schema@0.1.1`),
  generates `src/major_one/wire/` and `src/capability.rs` from them and
  from `capabilities.toml` (`just protos`), and `just check` fails a
  change that isn't an addition since the last release's baseline,
  `released/`, or generated code that isn't what they make
  (`schemas.toml`, at the repository's root, says where each is).

A new ability in major 1:

1. is a new field, a new kind (a field of `ToRelay`'s or `FromRelay`'s
   `oneof`, numbered after the last) or a new reason, in the schema, then
   `just protos`;
2. is converted at the edge, in `src/major_one/` (and in `src/legacy/own.rs`
   as legacy can't say it: such a frame is never sent in legacy), with the
   crate's own type in `src/frame.rs` gaining it;
3. is a capability where an end must know the other has it before using
   it: a name in `capabilities.toml` (with the release it came in), used
   only by its constant in `capability`, and sent only to an end that
   lists it;
4. keeps every frame within the frame limit at its biggest (the test in
   `src/major_one/tests.rs`);
5. gets a test in `crates/relay/` for its effect and for its refusal,
   over QUIC and, where the transport matters, over TCP;
6. is written into protocol.md in the same change.

A change that can't be an addition is a new major: the owner's decision,
with a gate of its own.

At each release, before its tag, `just schema-baseline` records the
schemas as the baseline the next is checked against; the release
workflow checks the tag against the previous tag's baseline (`just
schema-release <previous tag>`, which rehearses it)
(docs/engineering/releases.md). Major 1's golden bytes, every frame as
0.2.0 writes it, are in `golden/0.2.0/`, and every later build is held to
them: a frame added to the samples (`src/samples.rs`) gets its file
written with `YORI_GOLDEN=write` set for that test run alone, which
writes only the files not there yet and still compares every other, so
no file written is ever changed (`src/golden.rs`).

## Tests

The unit tests here hold legacy to 0.1.0's bytes, read and written by the
frozen types and by a live link (`golden/0.1.0/`, captured from 0.1.0's
own code), and major 1 to its own (`golden/0.2.0/`, with the majors
answer's); every kind at its biggest within the frame limit, and a place
split by size; unknown kinds, unknown reasons and unreadable frames in
both majors, and capability bounds; datagrams, the proof, the link (a
frame of an unknown kind read as one, after a packet that came first),
the pin, how each transport settles a major, the QUIC transport's
congestion window (1 MiB start, CUBIC backoff on loss, and bounded
recovery while application-limited), the HTTPS request and answer (a head
sent a byte at a time parsed once a line, one that starts with an empty
line refused at once, and only a `503` with the relay's own header taken
as the relay turning a machine away). What needs a relay to talk to is
tested in `crates/relay`, and a machine's end in `yori-relay-client`.

```sh
cargo nextest run -E 'package(yori-relay-protocol)'
```
