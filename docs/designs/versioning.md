# Design T9d.1j1: The relay protocol in protocol majors

Gate: [M9d](../gates/M9d.md) · Status: **Reviewed** (2026-12-09)

Written before the task's first line of code, reviewed by someone who didn't
write it, and kept true as the task is built: a fix that needs a new
mechanism changes this file first (`docs/stage-gates.md`, step 4).
When the task is built, what users and other agents need moves into the
docs it describes, and this file stays as the record of why.

## Today

- **Over QUIC** the one application protocol name is `yori-relay`, on both
  sides. **Over TLS on TCP** it is HTTP's, `http/1.1`: the client asks `GET
  /yori-relay` with `Upgrade: yori-relay`, and the relay answers `101` with
  `Upgrade: yori-relay`. The relay ends TLS on both. A request that isn't
  HTTP gets `400`; one that asks for no name the relay speaks gets `426`.
- Frames are postcard after a big-endian `u32` length; the body is at most
  1264 bytes. 9 kinds go to the relay and 13 come from it, a kind being its
  variant's index, new kinds only appended. Relayed packets go in datagrams
  of a fixed layout (a big-endian four-byte dial id, then the packet) where
  they can.
- A relay refuses anything but `Prove` before the proof (`NotProved`), and
  answers a kind it doesn't know `NotUnderstood` after it, carrying on. A
  known kind that doesn't decode ends the connection. A client skips a kind
  it doesn't know and ends the connection on `NotUnderstood`.
- `Prove` and `Challenge` carry `version: 2`, which nothing reads; the
  refusal `Version` is never sent.
- What is signed, MAC'd or hashed is hand-made bytes: the key proof (`yori
  relay key proof 2`, over the TLS export labelled
  `EXPORTER-yori-relay-key-proof`), the take-over's HMAC (`yori relay take
  over 1`) and a place's name, a hash (`yori relay place 1`). Those numbers
  separate domains; they are not versions.
- Machine-to-machine connections pass through as opaque packets: the relay
  never sees what is inside them, which is the machines' own protocol,
  versioned by the machines.
- One workspace version and one tag cover the program and the crate.

The deployed relay runs `yori-relay` 0.1.0, and machines on Yori 0.1.1 use
`yori-relay-protocol` 0.1.0. That protocol becomes the relay's **legacy**,
numbered 0 where a number is needed: the major before major 1.

## How majors move

The relay protocol's major moves with every other Yori protocol's: a Yori
release has one protocol major, and the relay's major 1 is the one Yori
0.1.2 brings. A release speaks its current major and the one before. A new
major is cut only when the owner decides; the release after a new major
ships deletes the speaker of the major before. So legacy is spoken by every
release of major 1, and dropped by the first release after major 2 ships.

## Promises

1. **The major is settled before the first frame**, by the QUIC application
   protocol name, or over TCP by the `Upgrade` exchange; no frame carries a
   version.
2. **One major, one promise.** Every release of major 1 works with every
   other release of major 1, relay and client, in both directions and in
   any order of updates.
3. **Legacy keeps working.** A relay and a client of this flow also speak
   legacy, byte for byte as 0.1.0 does, so the deployed relay keeps serving
   new machines and a new relay keeps serving 0.1.1's machines. Machines
   in different majors reach each other through one relay.
4. **An addition needs no version.** A new field, kind, refusal reason or
   capability changes no number and no branch on a version, as long as the
   frame stays within the limit, which never changes within a major.
5. **No major in common is said plainly** between releases of this flow,
   before any frame: the majors the relay speaks, so the side to update can
   be named. A peer that speaks only legacy is met only once legacy is
   dropped; a client of this flow then reads QUIC's
   `no_application_protocol`, or a `426` listing only `yori-relay`, as "the
   relay speaks only legacy: update the relay".
6. **Hand-made bytes are never encoded again.** The key proof, the
   take-over's HMAC, a place's hash and the TLS export label keep their
   layouts and labels in both majors.
7. **Tools hold the rules.** `just check` fails a schema change that isn't
   an addition within its major, a capability removed within a major, and
   generated code that doesn't match its schema; a release tag is checked
   against the previous tag's baseline.

## State

- **Per connection, in memory:** the major settled (0 or 1), for the
  connection's life; in major 1, the peer's capabilities (from `Prove` or
  `Challenge`), forgotten with the connection.
- **The relay's table** (places, dials, limits) is the same for every
  major. Each link encodes the relay's own types in its own connection's
  major, so a dial, its `Arrived` and `Ended`, its packets (by datagram or
  on the stream, as they came) and a take-over's `Place` cross between a
  legacy connection and a major-1 one. A take-over across majors is
  accepted: its claim is bytes from TLS and an HMAC, not an encoding.
- **The crate's public types stay its own.** The generated code is a
  private module; the crate converts at its edge, as today's frames are its
  own types.
- **In the repository:** the schemas (`.proto`, package `yori.relay.m1`),
  the generated code and its descriptors, the capability registry, the
  baseline of the last release (empty until the first release of major 1,
  since legacy isn't Protocol Buffers), and golden bytes: every legacy
  frame and datagram, both directions, captured from 0.1.0's code before it
  changes, and every major-1 release's, kept in `golden/<release>/` and
  read by every later release.
- **Files:** `relay.key` (PEM) is unchanged. The limits file is the
  operator's, read with unknown keys refused, as today: at start, an
  unknown key stops the relay and says which; when it is read again, the
  relay keeps its previous limits and says why.

## Messages

- **QUIC names.** The relay lists `yori-relay/1`, `yori-relay`,
  `yori-majors`, in that order; a client offers the same. The TLS library
  takes the first of the relay's names the client offered, so the newest
  major both speak wins with no retry. The deployed relay lists only
  `yori-relay`, so a new client settles on legacy with it, and a 0.1.1
  client settles on legacy with a new relay. A client reads which name was
  settled and speaks that.
- **`Majors` (QUIC).** Settled only when no major is in common. The relay
  opens its one bidirectional stream, as it does today, and writes one
  frame as the stream's first and only bytes, then finishes the stream and
  closes once the client has read it (or after a second), as a link closes
  today: a big-endian `u32` length, `YORI`, the lowest and the highest
  major it speaks as one byte each (legacy is 0), a big-endian `u16` length
  and a release in UTF-8 (at most 64 bytes), which the relay always sends
  empty (owner, 2026-12-09: a stranger learns nothing of the build; the
  majors are enough to name the side to update). The layout is the one
  every Yori protocol uses, frozen for every major; this
  crate keeps its own copy, with golden bytes, since it depends on no other
  Yori crate. A client refuses a length over 72. Such a connection counts
  against the relay's limits as any other.
- **TCP.** The name stays `http/1.1`. The client asks `Upgrade:
  yori-relay/1, yori-relay`. The relay's order decides, as over QUIC: it
  answers `101` with `Upgrade:` naming the newest it speaks among those
  asked, whatever the client's order. A client of this flow takes a `101`
  only when it names exactly one protocol, one it asked for; anything else
  is "not a relay". The deployed relay accepts that request (it compares
  whole items without case) and answers `Upgrade: yori-relay`. A relay
  asked for no name it speaks answers `426` with `Upgrade:` listing what it
  speaks, newest first; a client reads `yori-relay` as major 0 and
  `yori-relay/<n>` as major n, and ignores any other token. A request with
  no `Upgrade` gets the same `426`.
- **Frames of major 1.** `ToRelay { oneof … }` and `FromRelay { oneof … }`,
  inside the stream's frame `RelayFrame { oneof { control, packet { dial,
  bytes } } }`, with the same big-endian `u32` length and the same 1264-byte
  limit, which never changes within major 1. An address is `bytes ip` (4
  or 16 bytes, checked) and `uint32 port` (checked to fit 16 bits).
  `Place` is split by its encoded size, never by a fixed count, so a field
  added to its dials can't push it over the limit. Datagrams keep their
  fixed layout in both majors: a dial id and a packet are all they will
  ever carry, and their size is the packet budget.
- **Unknown and unreadable.**
  - A `ToRelay` or `FromRelay` `oneof` arriving unset is a kind not known:
    refused before the proof (`NotProved`), answered `NotUnderstood {
    field }` after it, skipped by a client. The relay finds the field's
    number by reading the frame's tags once more, in one place, since the
    library drops unknown fields.
  - A `RelayFrame` with neither `control` nor `packet` set, a known kind
    missing a field it needs, or a value out of range ends the connection,
    as an unreadable frame does today.
  - A refusal reason a client doesn't know is "refused for a reason this
    release doesn't know"; the connection carries on as the refusal's kind
    says.
  - A client sends only what the relay's capabilities list, so
    `NotUnderstood` still ends the client's connection: it means a
    mistake.
- **Capabilities, major 1 only.** `Challenge` carries the relay's, `Prove`
  the client's: at most 16 names of at most 32 bytes of UTF-8. A `Prove`
  breaking that is refused (`NotProved`); a client ends the connection on
  such a `Challenge`. Each end uses new behaviour only where the other
  lists it. `version` and the `Version` refusal are not in major 1; legacy
  keeps saying 2. A client of this flow speaking legacy sends exactly
  0.1.0's frames.

## Transitions

1. A connection opens; the major is settled by name or by `Upgrade`. No
   frame has been read or written yet.
2. Legacy: the link speaks exactly 0.1.0's frames, through the frozen
   legacy module. Major 1: the generated messages, converted at the
   crate's edge.
3. No major in common: `Majors` (QUIC) or `426` (TCP), then the connection
   closes; nothing else is read or written.
4. A link's frames to and from the table are the relay's own types, the
   same for every major (State).

## How it fails

- **Killed at a write:** the relay writes nothing; `relay.key` and the
  limits file are only read. A disk that fails is not in play.
- **The network cuts a connection mid-settle,** or between the `101` and
  the first frame: nothing was agreed; the client dials again as today.
- **A second client of the same key, in another major:** the take-over
  works as today across majors (State).
- **The peer is older (0.1.0 relay or 0.1.1 machine):** legacy is
  settled, and everything works as today.
- **The peer is newer, same major:** what it adds arrives as unknown
  fields, skipped, an unset `oneof` or an unknown reason, handled as above.
- **The peer speaks only a later major:** promise 5; nothing else happens.
- **A hostile peer:** frame limits, the proof-first rule and the
  capability bounds hold; `426` or `Majors` is sent once and the connection
  closes, counted against the limits. What isn't an HTTP request gets
  `400`.
- **The relay restarts:** it keeps no state across it; clients reconnect
  and settle again.

## Order

1. `yori-relay-protocol` and `yori-relay` move to 0.2.0 together (one
   workspace version and one tag; the crate's API changes, so the minor
   moves): major 1 and legacy, both ends. `yori-schema` is installed at a
   pinned version (`cargo install --locked yori-schema@0.1.1`), its check
   is in `just check`, and the release workflow and
   `docs/engineering/releases.md` gain the baseline step.
2. The relay is released and deployed. Until then, every new machine speaks
   legacy to it; after, every 0.1.1 machine still does.
3. Yori's relay client moves to the published crate, in Yori's daemon.

Any order of updates works, since every relay and client of the flow speaks
legacy; only the crate's publication has to come first.

## Tests

- Golden bytes of every 0.1.0 frame and datagram, both directions, read and
  written by the legacy module and by 0.1.0's code before it changes; every
  variant held; the `Majors` frame's bytes.
- Every kind at its biggest in major 1 (a `Place` split at the limit,
  addresses IPv6) fits the frame limit.
- Majors meeting, over QUIC and over TCP: a new client with a new relay
  settles major 1; a dialer in legacy and a listener in major 1 reach each
  other through one relay, and the reverse, a take-over across majors
  included.
- Released relays: this build's client against `yori-relay` 0.1.0 (and,
  once there is one, the latest release of major 1), fetched and checked as
  `relay-end-to-end` fetches daemons.
- `just released`: this build's relay with released daemons, its listener
  in legacy and in major 1, over UDP and TCP.
- A client offering only a major the relay doesn't speak: `426` over TCP,
  `Majors` over QUIC; a client reading a legacy-only `426`.
- Capability bounds, unknown kinds, unknown reasons and unreadable frames,
  each in both directions.
- `yori-schema check` in `just check`; the release step's baseline check.
- Yori's scenarios, in its daemon's repository, run 0.1.1 and newer
  machines through the deployed relay and the new one.

## Questions for the owner

1. **Should `Majors` name the relay's release?** Answered (2026-12-09):
   no. The relay sends an empty release, since anyone can ask for
   `yori-majors` before proving a key.

## Review

Reviewed 2026-12-09 against the code (tag `v0.1.0`). It found: connections
of different majors on one relay undescribed; no rule for unreadable
frames and unknown reasons; the frame limit capping additions; tests that
never met older relays; the `Upgrade`, `426` and `Majors` details; a
promise that a legacy peer can be told which side to update; the wrong
`400` case; signed bytes listed loosely; versions of the program and crate;
the limits file at start; capability bounds claimed for legacy. Each is
answered above; the release in `Majors` was the owner's question, answered.
