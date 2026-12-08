# yori-relay-protocol

What a machine and a relay say to each other.
A relay lets two machines with no direct path between them connect: each
connects to it and proves its device key, and it passes the packets of
the QUIC connection between the two, which it can't read
([relay-protocol](../../docs/protocol.md)).

This crate holds the protocol: the frames (`frame`), the link they travel on over
QUIC or over TLS on TCP (`link`), the proof of a device key (`proof`:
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

The frames are in `src/frame.rs`. Relays and machines are released apart,
so the frames change by shape, never by a version: `VERSION` stays 2,
for the relays of 0.4.38 that still check it. What is released is
frozen: every kind's fields, `Wire`'s variants, and every type inside a
frame (the enums `Refused`, `ListenRefused`, `DialRefused`, `PlaceDial`
and `KnownAs`, and the structs `Claim`, `Secret` and `DialId`). A relay
answers a kind it doesn't know with `NotUnderstood`, and a machine passes
over one (`frame::Kinds`, protocol.md, "Frames change by shape").

A new ability:

1. is a new kind of `ToRelay` or `FromRelay`, after the last, with
   `Kinds::COUNT` raised and an arm in the exhaustive test beside it
   (`frame/kinds.rs`);
2. adds the frame to the round-trip test, and pins its bytes;
3. is sent by a relay only in answer to a kind the machine sent, while
   machines of 0.4.38 (which end the connection on a kind they don't
   know) are served; and by a machine only once the hosted relay
   answers `NotUnderstood`, saying how it falls back at a relay that
   doesn't know it;
4. gets a test in `crates/relay/` for its effect and for its refusal,
   over QUIC and, where the transport matters, over TCP;
5. is written into protocol.md in the same change.

## Tests

The unit tests here cover every frame's round trip, that every kind is
counted, datagrams, the proof, the link (a frame of an unknown kind read
as one, after a packet that came first), the pin, the HTTPS request and answer (a head sent a byte at a
time parsed once a line, one that starts with an empty line refused at
once, and only a `503` with the relay's own header taken as the relay
turning a machine away). What needs a relay to talk to is tested in
`crates/relay`, and a machine's end in `yori-relay-client`.

```sh
cargo nextest run -E 'package(yori-relay-protocol)'
```
