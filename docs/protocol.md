# Relay protocol

What a machine and a relay say to each other: the relay's contract, apart
from the daemon's client protocol. The words it uses are the glossary's,
[product.md](product.md#vocabulary).

## The relay protocol (`yori-relay`)

Built (D33;
`crates/relay-protocol`, with the handshake both ends open a link and
prove a key by, a machine's end in the daemon's `yori-relay-client`, and the relay
that speaks it in `crates/relay`),
hardened since. It is what a machine
and a **relay** say to each other, so that two machines with no direct
path can pass the packets of the QUIC connection between their device
keys through it. The relay reads none of what it
passes. It is apart from the client protocol: nothing here changes
`PROTOCOL_VERSION`. The daemon's `yori-net` puts QUIC over this.

**Protocol majors** (D35). Relays and daemons are released apart, and a
relay has no say in what daemons speak: it refuses a machine only for a
proof that fails or at its limits (below). So a connection speaks one
**protocol major**, settled as it opens, before its first frame, and kept
for its life:

- **Legacy** (major 0): the protocol of release 0.1.0, which the relay
  deployed then and the machines of Yori 0.1.1 speak. This release speaks
  it byte for byte as 0.1.0 does, its frames frozen, held to 0.1.0's own
  bytes (`crates/relay-protocol/golden/0.1.0/`), until the first release
  after major 2 ships drops it.
- **Major 1**: the frames in Protocol Buffers, from the schemas in
  `crates/relay-protocol/proto` (package `yori.relay.m1`), with
  capabilities (below).

Within a major the protocol changes only by addition: a new field, kind,
refusal reason or capability changes no number and no branch on a
version, and nothing released is removed or renumbered (`yori-schema
check`, in `just check`, holds major 1's schemas to it). A change that
can't be an addition is a new major. Each end speaks every major from
its oldest to its newest, and the newest both speak is settled, with no
retry:

- **Over QUIC**, by the TLS application protocol names. A relay and a
  machine both list `yori-relay/1`, `yori-relay`, `yori-majors`, in that
  order; the TLS library takes the first of the relay's names the machine
  offered. `yori-relay` is legacy's name, the only one the relay deployed
  then and 0.1.1's machines list, so they settle legacy with this release
  and this release with them. `yori-majors` is settled only when no major
  is in common: the relay then opens its one stream and writes the
  **majors answer** as its first and only bytes, finishes the stream, and
  closes the connection once the machine has (or after 1 s): a big-endian
  `u32` length, `YORI`, the lowest and the highest major it speaks (a byte
  each, legacy 0), a big-endian `u16` length and a release in UTF-8, at
  most 64 bytes, which the relay always sends empty (anyone may ask before
  proving a key; the majors alone name the side to update). A machine
  refuses a length over 72. Such a connection counts against the relay's
  limits as any other, and proves nothing.
- **Over TCP**, by the request's `Upgrade` (below): a machine asks for
  `yori-relay/1, yori-relay`, and the relay answers `101` naming the
  newest it speaks among those asked, whatever their order. A machine
  takes a `101` only when it names exactly one protocol, one it asked
  for. Asked for none it speaks (or nothing), the relay answers `426
  Upgrade Required`, its `Upgrade` listing the majors it speaks, newest
  first; a machine reads `yori-relay` as major 0 and `yori-relay/<n>` as
  major n, and passes over any other token.

So the side to update is named plainly: a machine that speaks only majors
newer than the relay's says the relay needs updating, and one that speaks
only older ones that it does. Once a release no longer speaks legacy, a
relay that speaks only legacy answers it QUIC's `no_application_protocol`,
or a `426` listing `yori-relay` alone: "the relay speaks only legacy:
update the relay".

Machines of different majors meet through one relay: its table (places,
dials, limits) is the same for every major, and each connection is told
everything in its own connection's major, a dial, its packets and a
take-over across majors included (a take-over's claim is bytes from TLS
and an HMAC, not an encoding). The bytes a key signs or a place's secret
is proved by never pass through either encoding: the key proof, the
take-over's HMAC, a place's hash and the TLS export label (below) are
the same in every major.

**What a newer end adds**, and how each major tells it:

- **Legacy**: a new kind was one after the last. A relay answers a proved
  machine's control frame of a kind past its last with `NotUnderstood {
  kind }`, and the connection goes on; a machine passes over one from its
  relay. `Prove` and `Challenge` carry `version`, always 2, which nothing
  reads. The relays of 0.4.38 refused a proof of another version with
  `Refused(Version)`, which this release reads as a reason it doesn't know.
- **Major 1**: a field this end doesn't know is passed over. A `ToRelay`
  or `FromRelay` whose `oneof` arrives unset is a kind this end doesn't
  know: before a proof it is `Refused(NotProved)`; after it the relay
  answers `NotUnderstood { field }`, the kind's field number (found by
  reading the frame's tags once more), and the connection goes on; a
  machine passes over one. A refusal reason this end doesn't know (or
  none, 0) is "refused for a reason this release doesn't know", and the
  connection goes on as that refusal's frame says. A `RelayFrame` with
  neither a control frame nor a packet, a kind this end knows missing what
  it needs (an address, 32 bytes of a key, a nonce, a secret or a pin), or
  a value out of range (an address of other than 4 or 16 bytes, a port
  past 16 bits, `keeps_place` past 16 bits) ends the connection, as bytes
  that are no frame do. So a new kind of place dial (`PlaceDial`'s
  `oneof`) or of naming a relay (`KnownAs`'s) is no new frame: an end
  that doesn't know it finds its frame missing what it needs and ends the
  connection. Such a kind is sent only where the other end's capabilities
  list it.
- **Capabilities** (major 1 only): what each end says it can do,
  `Challenge`'s the relay's and `Prove`'s the machine's, at most 16 names
  of at most 32 bytes of UTF-8 each, from the registry
  (`crates/relay-protocol/capabilities.toml`, which has none yet). Each
  end uses new behaviour only where the other lists it, so a machine
  sends only what its relay lists, and `NotUnderstood` still means a
  mistake. A `Prove` past those bounds is refused `NotProved`; a machine
  ends the connection on such a `Challenge`. Legacy has none.

**Reaching a relay.** A relay serves UDP and TCP on one port number, 443
unless its address gives another. A machine holds
one connection to it:

- **QUIC over UDP**, the major settled by its application protocol name
  (above). The relay opens the connection's
  one bidirectional stream; a machine opens none. Every connection's
  address is validated (a retry) before it counts for anything. The
  connection starts at a UDP payload of 1232 bytes, which fits the
  smallest IPv6 path, and looks for what its path really carries from
  then on. Until it has measured a round trip it assumes 100 ms (both
  ends), so a lost handshake packet goes again after 300 ms and 900 ms:
  one loss never sends a machine to TCP, below, for as long as that
  connection lasts. Its congestion controller is CUBIC starting at a
  1 MiB window, and while its window is below 1 MiB, clean
  acknowledgements grow it back toward 1 MiB even when the connection is
  application-limited: each connection carried inside its datagrams
  already runs its own congestion control, so a small outer window (or
  one shrunk by isolated losses while low-rate traffic runs) must not
  queue datagrams and make a yielding connection inside back off, while
  real congestion on the outer path (including reliable stream fallback
  or a sender that doesn't yield) still backs off as CUBIC does.
- **TLS 1.3 over TCP**, when the relay's UDP port gives no connection
  within 1 s, started as an **HTTPS request upgraded to the
  frames** (HTTP/1.1, RFC 9110, 7.8): the TLS
  session speaks HTTP/1.1's ALPN (`http/1.1`), and the machine's first
  words are

  ```
  GET /yori-relay HTTP/1.1
  Host: relay.example.org
  Connection: Upgrade
  Upgrade: yori-relay/1, yori-relay
  ```

  (`Host` with `:port` when it isn't 443). The relay answers `HTTP/1.1 101
  Switching Protocols` with `Connection: Upgrade` and `Upgrade:` naming
  the major it settled (above), and that major's frames follow at once,
  both ways. Anything else is
  answered as a web server answers what it doesn't serve, and closed:
  `404` for another path or method, `426 Upgrade Required` (with
  `Upgrade: yori-relay/1, yori-relay`) for the path without the upgrade
  or asking for no major the relay speaks, `400` for
  what isn't a request, as soon as a byte no head holds (a control
  character) comes, before it ends a line. A head (the request's or the
  answer's lines and headers) is at most 8 KiB and 32 headers: one that
  doesn't end within 8 KiB is answered `400`, and so is one that starts
  with an empty line, which neither end ever sends. A head is parsed
  again only when a read brings a line's end or such a byte, so one sent
  a byte at a time costs a parse for each of its lines (at most 34: its
  first, 32 headers and its end), not for each byte. All of it is inside
  TLS that the relay ends, so from outside a
  firewall that doesn't decrypt sees ordinary HTTPS on 443, and nobody
  on the way sees the upgrade (`yori-relay` stays its name). Each transport speaks its own application protocol names alone: QUIC the relay
  protocol's, TCP HTTP/1.1's (or none, which HTTP takes to mean
  HTTP/1.1); TLS that offers only the other's is refused in its
  handshake.

Either way the TLS is the relay's, not the device keys': the relay shows
a certificate and the machine none. The certificate is checked for the
relay's name against the system's trusted roots, or, for a relay without
a public name, accepted only if it holds the key with the **pin** the
machine was given: `sha256:` and the 64 hex digits of the SHA-256 of the
certificate's SubjectPublicKeyInfo. A relay that fails its check is
never spoken to. No tickets, no resumption, no early data.

**Its certificate**. A relay given its
certificate and key as files reads them again every 2 s, and shows a
renewed certificate to every new connection, over UDP and TCP, once two
looks running found the same files (as its limits file, below): the
connections there go on, their TLS done. A connection keeps what it was
shown as it arrived: its proof must name that certificate, so a renewal
between its handshake and its proof refuses nobody, and a QUIC
handshake sent a retry before a renewal finishes after it (retry tokens
are sealed with one key for as long as the relay runs). The log says the
certificate changed, and its new pin when the key is new. New files
that can't be used (a certificate that isn't one, a key that isn't the
certificate's, what isn't a regular file) are said in its log, and the
certificate shown stays as it was. Its files, and the limits file, are
never waited on: a FIFO given for one is refused. A relay given no
certificate makes a key of its own the first time (P-256, `relay.key` in
its Yori home: written privately and atomically, never written over,
never said, read without following a link) and shows a certificate it
signs for it each time it starts; machines know it by that key's pin,
which `yori-relay` prints as it starts and `yori-relay --pin` prints
alone. Its Yori home is `YORI_HOME`, else `~/.yori`, as `yori relay`'s
was, so a relay moved from `yori relay` keeps its key and its pin.

**The relay ends its own TLS**, on its
own machine with nothing in front of it: a proof of a key is bound to
the machine's TLS session with the relay (below), over TCP as over QUIC,
and anything that ended that TLS would have a session of its own.

**No web proxies**. A machine's TCP goes straight
to its relay, never through a web proxy: `HTTPS_PROXY` and the system's
proxy settings aren't read. A network that lets traffic out only through
a proxy reaches no relay, and is told so (below).

**When a relay isn't reached.** A machine tries the relay's addresses
it found last, a fresh lookup joining as it answers ("Taking a
connection over", below, says which), over UDP to each it has a route
to at once, then over TCP to an address of each kind (IPv4, IPv6) at
once, and keeps what each attempt said: an answer one got is said
though another never answers, and a path that drops everything never
keeps another from being used. A socket bound to one address tries only
that address's kind. A QUIC handshake that finished is UDP answering: the relay then has
10 s to open its stream. Nothing a QUIC handshake that failed says is
the relay's for certain (a refusal comes in a packet anything on the
path can send, and a certificate is shown before anything proves its
key is there), so only the machine's own setup failing ends the attempt
over UDP: after a refusal, or a certificate past its dates, TCP is
tried too, where the relay's word comes inside TLS that checked.
Its end gives the case as a value (`ConnectFailed { relay, why }`, in
`yori-net`), which the daemon carries into its log and its dial errors
(`DialError::RelayUnreached`, for a dial through a relay alone) within
its process. What reaches a client is its words for now: showing the
case in the app and the command line is a protocol addition. The words say
only what is true of each case:

| Case (`Why`) | When | Said |
|---|---|---|
| `Unresolved` | The relay's name has no address | It may be written wrong, or this machine can't look names up now |
| `Blocked` | Nothing answered over UDP and no TCP connection was made (in 10 s) | Neither got through: the network doesn't let the connection out, or the relay isn't there; Yori doesn't go through web proxies, so a network that lets traffic out only through one can't reach a relay |
| `Stalled` | Nothing answered over UDP; TCP connected, and its TLS or the relay's answer didn't come in 10 s more | The relay, or something on the path to it, took the TCP connection and then said nothing in time |
| `NotItsCertificate` | Nothing answered over UDP; over TCP the certificate isn't the one given | Something on the network reads encrypted traffic, or the relay isn't the one given (its pin or certificate changed): over TCP alone the two look the same |
| `Expired` | The relay's certificate is past its dates (or not yet good): over TCP; or over UDP, where TCP was neither the relay turning the connection away nor shown a certificate that isn't the relay's (no connection, nothing said in time, or another failure) | It has expired, or this machine's clock is wrong |
| `Intercepted` | Over TCP the certificate checked, and the relay didn't take a proof bound to the machine's TLS | `something on this network reads encrypted traffic; the relay can't be reached through it`: something ended that TLS (a proxy whose certificate the machine's system trusts) |
| `Busy` | The relay turned the connection away over TCP, saying it is busy (its `503` with `Yori-Relay-Turned-Away: busy`): it held as many connections as it takes, or as many unproved as it takes, with none it could end to make room; a range the address is in had as many unproved as it takes; or the relay had no room to remember the address's ranges | It is taking no more connections now; trying again shortly may work |
| `TooFast` | The relay turned the connection away over TCP, saying new connections from the address, or a range of addresses it is in, come faster than it takes them (`Yori-Relay-Turned-Away: too-fast`) | That, and that trying again shortly may work |
| `NearlyFull` | The relay turned the connection away over TCP, saying it is nearly full and the address, or a range of addresses it is in, already holds its fair share (`Yori-Relay-Turned-Away: nearly-full`) | That what is left goes to those that hold less, and that trying again later may work |
| `KeyAtLimit` | The relay refused the proof: the key has as many connections as it allows | That |
| `AddressAtLimit` | The relay refused the proof: the address, or a range of addresses it is in, has as many proved connections as it allows | That, counting every machine behind it |
| `ProofRefused` | Over UDP, the relay didn't take the proof | That |
| `Unreachable` | Anything else answered over UDP (a refusal TCP didn't confirm, a certificate that fails there too, a close, a stream that never came), or TCP failed another way (a `503` without the relay's own header is anything on the way answering, said with its status); and a certificate past its dates over UDP with one over TCP that isn't the relay's, since the second may be a network reading the traffic, which the first, shown before anything proved its key, never hides | What each transport said |
| `Failed` | The relay broke the protocol (no challenge; a challenge listing capabilities past their bounds; `NotTakenOver` to a proof that took nothing over), or the machine's own setup failed | What it was |

**Frames.** The stream carries frames, each a length (4 bytes,
big-endian, at most 1264, in every major) and the frame, as the
connection's major encodes it: in legacy a postcard value, in major 1 a
`RelayFrame`:

```
legacy:  Wire = Control(frame) | Packet { dial: u32, packet: bytes }
major 1: RelayFrame { oneof frame { bytes control = 1; Packet packet = 2 } }
         Packet { uint32 dial = 1; bytes packet = 2 }
```

In major 1 `control` holds a `ToRelay` or a `FromRelay`, each a `oneof`
of the kinds below, its fields as the tables say; an address is `bytes
ip` (4 or 16) and `uint32 port`.

A **packet** is one QUIC packet of the connection between two device
keys, at most 1200 bytes, never empty. Over QUIC it goes in a datagram
(the dial as 4 bytes big-endian, then the packet as it is), never sent
again when lost. While the path isn't known to carry that in one datagram
(a whole packet and its dial need about 1240 bytes of UDP payload: the
first moments of a connection, and for good on a path that carries only
IPv6's minimum), and always over TCP, it goes as a `Packet` frame on the
stream. Either end takes both. A machine sends a packet on the stream on
purpose where it must not be lost: a listener leaving its relay sends
its closes so. A
relay passes a packet on the way it came, so one that came on the
stream reaches the far end on the stream. A packet that is empty or
over 1200 bytes is passed over. A control frame of a kind this end
doesn't know (in legacy it starts with `Wire`'s 0, then a kind's number
past this end's last, read as postcard reads every number; in major 1
its `oneof` is unset) is not read further: a relay answers it
`NotUnderstood`, and a machine passes over it. Any other frame that
doesn't decode, or has bytes after it, ends the connection.

Control frames are never dropped while a connection lasts. An end that
lets 256 of them wait unread isn't reading: the other end hangs up, so
that both start again from nothing rather than disagree about what was
said. Packets waiting for a stream (at most 256) are dropped past that,
as a network drops them. Control frames are read in the order said,
each ahead of the packets waiting, but for one said **in turn**, read
after every packet sent on the stream before it: a machine's `Leaving`,
and everything a relay tells a connection of its dials (`Ended` and
the rest).

A machine says (`ToRelay`):

| Frame | Meaning |
|---|---|
| `Prove { key: [u8; 32], relay: KnownAs, signature, takes_over: Option<{ place: [u8; 32], proof: [u8; 32], number: u32 }>, capabilities }` | This connection is this device key's, for the relay known as `relay` (below), and with `takes_over`, it takes over the place of that key named `place`, whose secret `proof` proves, as that machine's take-over `number` ("Taking a connection over", below); `capabilities` are the machine's, in major 1 (legacy's `Prove` has `version: u16` first instead, always 2). |
| `Listen` | Receive the dials made to this connection's key. |
| `Dial { ask: u32, to: [u8; 32] }` | Reach whoever listens for the key `to`. `ask` comes back with the answer. |
| `Cancel { ask }` | Never mind the dial asked for with `ask`, if it isn't open yet. |
| `Accept { dial }` | A listener has heard of the dial `Arrived` told it of. |
| `HangUp { dial }` | This end is done with a dial. |
| `Ping` | Answered with `Pong`. Sent every 10 s, and at once when the machine has sent something and heard nothing since for 2 s ("Taking a connection over", below). |
| `HoldsSecret` | A connection that took a place over has heard its `Proved`: the secret its take-over proved takes the place no more ("Taking a connection over", below). |
| `Leaving` | This machine is done with the place this connection holds: the relay ends its listening and dials (their other ends told `Ended`), forgets the place at once, and hangs up ("When a holder goes", below). From a connection whose place another holds it is as anything such a connection says: hung up on, the place untouched. |

A relay says (`FromRelay`):

| Frame | Meaning |
|---|---|
| `Challenge { nonce: [u8; 32], capabilities }` | A connection's first frame, always the first kind, of this shape: `capabilities` are the relay's, in major 1 (legacy's has `version: u16` first instead, always 2, which a machine doesn't read). |
| `Proved { address, secret: [u8; 32], keeps_place: u16 }` | The key is proved, and any place it took over is this connection's now; `address` is where the relay sees this machine, `secret` this connection's, for a later one to take it over by, and `keeps_place` the seconds the relay keeps a quiet place ("When a holder goes", below), which a machine takes as no less than 30 and no more than 600 whatever it says. |
| `Refused(why)` | The proof wasn't taken: `NotProved`, `TooManyConnections` (the key's), `TooManyFromAddress` (the proved connections of an address or a range it is in), `NotTakenOver` (no connection of that key with that secret is there, or none a take-over of that number may take). In legacy they follow `Version { relay }` on the wire (said by relays of 0.4.38 to a proof of another version, and never since); in major 1 they are numbered from 1. The relay then hangs up. |
| `Listening`, `NotListening(AlreadyListening)` | The answer to `Listen`. |
| `Dialed { ask, dial }` | The dial is open: packets pass, named `dial`. |
| `NotDialed { ask, why }` | `NobodyListening`, `AlreadyDialed`, `TooManyMachines`, `TooManyDials`, `ListenerBusy`, `NoAnswer`. |
| `Arrived { dial, address }` | To a listener: someone dialed its key, from `address` as the relay saw it. |
| `Ended { dial }` | The other end of a dial is done with it, or gone. |
| `Limiting` | This key is past the relay's limits: its packets are held back. At most once a minute. |
| `Pong { address }` | Where the relay sees this machine now. |
| `Place { listening, dials: [Asked { ask, dial, open } \| Arrived { dial, address, open }], more }` | Said right after a take-over's `Proved`: what the place has, as it is then, in frames of at most 32 dials in legacy, and in major 1 as many as a frame holds by their encoded size, the last with `more: false` ("Taking a connection over", below). Only then: a machine ends a connection on which one comes at any other time, or that says a place has more than 1024 dials. |
| `NotUnderstood { kind: u32 }` | To a proved machine holding its place: it sent a control frame of `kind`, which this relay doesn't know: in legacy the kind's number, in major 1 its field number, sent as `field`. The connection goes on. Only in answer: this build sends no kind a relay of 0.4.38 doesn't know, so a machine of this build ends the connection on hearing it. |

**Proving a key**. The relay's first frame is
a challenge of 32 random bytes. The machine answers with its device key,
the relay as it checked it (`KnownAs`: `Name(host)` for a relay checked
by its name, `Pin([u8; 32])` for one known by its pin) and that key's
Ed25519 signature over

```
"yori relay key proof 2\0" || nonce || relay || exported
relay = "n" || length (8 bytes, big-endian) || name   |   "p" || pin
```

where `exported` is 32 bytes exported from this TLS session (RFC 8446,
7.5), over QUIC or over TCP, under the label
`EXPORTER-yori-relay-key-proof` with no context. The relay takes the
proof only for itself: a name its certificate shown now is valid for, or
the pin of its key. So a proof is good for one connection (the
challenge), in one TLS session (the exported bytes), at one relay (its
name or pin): nothing that ends the TLS between them can use it, and a
device key signs nothing else that starts with that label.

Until a proof is taken the relay takes no other frame and passes
nothing: anything else first, a signature that isn't that key's over
this connection's challenge and session, or a relay that isn't this one
is `Refused(NotProved)`, a frame of a kind the relay doesn't know among
them, and so is a proof listing capabilities past their bounds. One time, 10 s, covers a connection's
handshake, its request over TCP and its proof: one that hasn't proved a
key by then, wherever it stalled, is hung up on and its slot given
back. A proved connection that proves again is hung up on. A connection
is turned away in this order: at its arrival, by the relay's and its
ranges' limits (QUIC's refusal, or TCP's `503`); then its proof
(`NotProved`); then its ranges' `proved`
(`TooManyFromAddress`); then its key's count (`TooManyConnections`,
once none of its key's quiet places could make room) or, for a
take-over, the place it claims (`NotTakenOver`).

**Taking a connection over**. A relay never
carries a connection to another address (its QUIC migration is off), so a
machine whose own addresses change reaches its relay again from where it
is now, on a new connection, and takes the old one's place over: the
relay hands it that connection's listening and every dial on it, with
their numbers, and hangs the old one up. The connections through the
relay go on, and the dials' other ends notice nothing.

- **The secret.** `Proved` gives each connection 32 bytes drawn at random
  by the relay, known only to it and the machine and never sent again. A
  take-over carries, in its `Prove`, `takes_over`: HMAC-SHA256 under that
  secret over `"yori relay take over 1\0"` and the 32 bytes the new
  connection's TLS session exports for the key proof (above). It counts
  only on the connection it was made for, to the relay whose certificate
  the machine checked there, beside a proof of the same key; a secret is
  the one relay's that drew it, so another relay has no connection it
  names. With it goes `place`, the place's name: SHA-256 over `"yori
  relay place 1\0"` and the secret, which tells nothing of the secret
  and lets the relay find the one place meant at once and check one
  proof. The relay takes it only for a connection that is there now, of
  the key proved beside it, named by that secret, and for a `number`
  higher than the take-over's that gave the place its holder (0 for a
  place never taken over): one gone (its grace over, or ended at once:
  "When a holder goes", below), another key's, another place's name or an
  earlier number is `Refused(NotTakenOver)`. Once taken, the
  place has the new connection's secret, and the machine makes one
  take-over at a time, numbered from 1 for its connection, each with the
  secret the last that was taken was given.
- **A take-over lost on the way**. Until the
  new holder says `HoldsSecret`, which a machine says as soon as it reads
  `Proved`, the secret its take-over proved takes the place over too: the
  new connection may be lost (its network gone, a crash, a reset) before
  `Proved` reached the machine, which then holds only that secret. Such a
  holder that is gone without saying it leaves the place quiet, as any
  holder gone quiet does ("When a holder goes", below), and a take-over
  meanwhile may prove either secret. The number makes two take-overs with one
  secret safe: of two with the same number the second is refused, and a
  take-over the machine gave up on, whose proof reaches the relay only
  after the one it made next, never takes the place from that one. The
  secret before needs the key's proof beside it as any take-over does,
  and only the machine and the relay ever held it, inside TLS: it lets
  in nobody a fresh connection of that key wouldn't. A relay that starts
  again knows no place, and refuses every take-over `NotTakenOver`.
- **What moves.** The place's listening and its dials, open or not, with
  their numbers, each as it is: what is said to the place from then on
  goes to the new connection, the answer to a dial asked for and not
  open yet among it. Right after `Proved`, and before anything else, the
  relay says what the place has (`Place`):
  whether it listens, and every dial, those it asked for with their
  `ask` and those made to it with where they came from, each open or
  not. Whatever the old connection was told and the machine never heard
  (a dial ended, an answer, a dial made to it) is so put right. The old
  connection is hung up at once, and nothing it still sends acts on the
  place: once another connection holds a place, the relay hangs up on
  what the one before says.
- **Limits.** The place keeps its slot in its key's count, so a key
  with every connection it may have still takes one over; the new
  connection takes an admission slot of its own, as any does, and a
  quiet place keeps its last holder's (counted among the relay's
  connections and its ranges' proved). How fast a
  place may make dials, and how long each dial it asked for waits for its
  listener, go with the place, whichever connection holds it.
- **At the machine** its connection's holders keep the same connection
  and its events; what they send goes over the new one from the moment
  it is proved, and the old one's end, heard first or after, ends
  nothing. What they asked and wasn't answered waits on, and the
  machine squares what it knows with what the place has: a dial it knew
  that the place hasn't is ended (its holders told `Ended`); a dial it
  asked for that the place has open is answered, and one it has not yet
  opened is left for its answer; one asked on an earlier connection that
  the place never had is asked again; a dial the place has that nobody
  here wants is hung up or taken back; one made to the place that its
  holders never heard of is told and accepted, and one accepted here
  and not there is accepted again. The place's dials pass their packets to the new connection
  from the moment it is taken, in datagrams, which never wait for the
  `Proved` said before them on the stream: a packet that comes ahead of
  `Proved` is one of the place's, kept and given to the holders first,
  and never taken for a relay that hung up. A machine takes its
  connection over each time its own addresses change (its interfaces',
  never what the relay says of it), tried again after 1 s, doubling to
  8 s (`take_over_retry_most`), while the relay can't be reached from
  there, until it is taken over, the connection is over, or the place's
  deadline is too near: the relay keeps the place until it last heard
  this machine `keeps_place` ago, so no attempt starts later than 2 s
  (`take_over_least`) before then, and each attempt's own waits (UDP's
  patience, TCP's, the proof's) are cut to the time left; with none left
  for UDP, nothing is sent over it, since a handshake given up at once
  may still reach the relay and take the place TCP then finds taken. An attempt
  races a QUIC handshake to each of the relay's addresses as last looked
  up (at most 8 of each family) that the machine has a route to and its
  socket can send to, a fresh lookup joining as it answers and taking the
  cache's place; the first to complete is the one the key is proved on,
  and every other is dropped before it proves anything. TCP, after UDP's
  patience, goes to the same addresses. A relay written as an IPv4 address,
  from a machine with no route for it (an IPv6-only network), is reached
  through the network's NAT64 too: on
  macOS by the address the system's resolver synthesizes for it; elsewhere
  by the NAT64 prefix of the interface new IPv6 traffic leaves by, for
  that interface's epoch, made as RFC 6052 says: the prefix its routers
  advertised (PREF64, RFC 8781; on Linux taken from the kernel's
  `RTNLGRP_ND_USEROPT` message itself, the one thing the system says that
  is taken rather than only waking a look), for as long as its lifetime
  lasts, or else the one its DNS64 shows for `ipv4only.arpa` (RFC 7050),
  looked up no longer than the attempt can wait and kept for that epoch.
  A new epoch learns its own. One under way when the addresses
  change again is given up and made again from where the machine is
  then: from a network it has left it can't finish. One that comes to
  nothing, or is given up, ends nothing: the next takes the place over
  with the secret before, and the connection, its old transport
  connection over or not, waits for it until the relay was last heard as
  long ago as its `Proved` said it keeps a place (`keeps_place`, taken as
  30 s to 600 s). One refused `NotTakenOver` ends the connection at once, and a
  listener comes back to its relay as after any loss of it. A listener's
  place and a dialer's alike.
- **A relay that stops answering** is taken over from too: a NAT that
  rebinds the machine, or re-pools it, changes nothing the machine sees, and
  the relay drops what comes from the new source. The machine notes when it
  last heard the relay (any frame or packet) and keeps a smoothed round trip
  of its `Ping`s and their `Pong`s, over UDP and TCP alike. Once it has sent
  something and heard nothing since for 2 s (`relay_ask_after`) it sends
  a `Ping` at once, one such at a time; once a `Ping` has had nothing
  heard after it for the answer wait (the larger of 3 s,
  `relay_answer_wait`, and three probe timeouts of the round trip: its
  smoothed value plus four times its variation) the relay counts as not
  answering, said once until it is heard again. So the relay is found
  silent within 5 s of the first thing sent that it didn't answer while
  traffic flows, and within 13 s of going silent when idle. Nothing is
  counted while a take-over is under way, nor for the answer wait after
  one is proved: a socket closed under a `Ping` by a move leaves it
  unanswered, and that is the move's take-over already running. Such a
  take-over starts at once, unless the last one was such a take-over
  proved less than 30 s ago (`relay_stable`): then after 1 s, doubling
  each time that repeats, at most 8 s (`take_over_retry_most`); a move's
  take-over starts the gap again from nothing. A dialer's place takes
  over from a fresh socket, the old one kept while connections dialed
  straight from it use it; a listener from its one socket.

**When a holder goes**. How a place's holder went decides what becomes of
the place:

- **Gone quiet**: silent for 30 s, its transport failed or was closed
  without `Leaving`, or it let 256 control frames wait unread (the relay
  hangs up on it, as above): whoever dials a listener can fill its queue
  once its network is gone, so not reading is no fault of its own. Its machine may have moved, so the place waits for a
  take-over, its listening and dials kept (what comes for it meanwhile is
  lost, as on a cut network), until that holder was last heard the
  relay's grace ago: 90 s unless `yori-relay --place-grace` gives another,
  60 s to 600 s (a holder is found silent only 30 s after it was last
  heard, so a grace no longer would end its place as it is found quiet),
  and told in `Proved`'s `keeps_place`. A take-over in that
  time takes it; after it the take-over is refused and the place is gone,
  its dials' other ends told `Ended`. A **quiet place** keeps its key's
  connection slot and its last holder's admission slot, counted as
  proved.
- **`Leaving`**, on the transport that holds the place: the place ends at
  once, as above. The relay reads a connection's frames in order, and
  after `Leaving` reads nothing more of it: it ends the place, then hangs
  up, so a `Ping` the machine sends after `Leaving` is never answered,
  and the hang-up tells the machine `Leaving` was read. (Why a hang-up
  and not a `Pong`: the connection holds nothing once its place is gone,
  and hanging up gives its admission slot back at once.)
- **At the machine**, `Leaving` is said whenever it gives its place up
  on purpose: on the
  transport that holds
  the place, then a `Ping`, after which it waits for the relay to hang up,
  at most 2 s (`relay_leave_wait`), before closing the connection itself.
  A take-over under way is waited for first, never given up mid-way (the
  relay may have handed it the place), at most as long as a take-over
  takes, and none starts after. While
  no transport holds the place (its own ended, and a take-over is
  awaited) nothing is said, and the relay keeps the place for its grace.
- **Hung up on by the relay** for what it sent (a frame that doesn't
  decode, a frame never sent there such as a second `Prove`): only its
  holder could have sent it, so the place ends at once, with no grace.
- **A quiet place ends sooner**, as on `Leaving`, when a connection of
  its key says `Listen` while the quiet place is the key's listener
  (the machine's daemon came back on a fresh connection: the new one
  listens), and when a new connection proves its key while the key has as
  many connections as `[key] connections` allows: the key's
  longest-quiet place ends and the new connection takes its slot, when
  ending its quiet places makes room for it, and only once its ranges'
  `proved` had room for it, so one refused for those ends none. A full
  relay ends the place quiet longest of a range over its fair share for
  a new connection ("How a new connection is let
  in", below).

**Listening and dialing.** One connection may listen for a key: a second
`Listen` for it is `NotListening(AlreadyListening)` while the first
connection's holder is there, and changes nothing for the first; while
the first is quiet, the second listens and the first ends
("When a holder goes", above). Any proved connection
may dial. A `Dial` to a key somebody listens for makes a **dial**: the
relay gives each end a number for it of that end's own connection, tells
the listener `Arrived` with the dialer's address, and, once the listener
answers `Accept`, tells the dialer `Dialed`. From then on a packet either
end sends on its number comes out at the other end on that end's number.
So a listener hears of a dial before any packet of it, and a connection
gets only what was dialed to it or the answers to its own dials: a packet
on a number that isn't an open dial of the connection that sent it goes
nowhere.

A dial the listener hasn't accepted within 10 s is given up: the dialer
is told `NotDialed(NoAnswer)` and the listener `Ended`. Before that the
dialer may take it back with `Cancel { ask }` (the listener is told
`Ended`; nothing is said back). An open dial ends for both when either
sends `HangUp` or its connection ends (`Ended`, or
`NotDialed(NobodyListening)` to a dialer still waiting). The relay keeps
a dial, and a key's place, only while their connections live, and for a
holder gone quiet its grace.

Whatever the limits file says, a connection dials a key once at a time,
has at most 256 dials of its own making, and makes at most 16 at once
and 4 a second after (`TooManyDials`); and a listener is told of at most
32 dials it hasn't accepted (`ListenerBusy` to the next dialer). A place
has at most 1024 dials, those it asked for and those made to it
together (`TooManyDials` past it for its own, `ListenerBusy` for one to
it), so what is said of a place taken over is at
most 33 frames, `Proved` among them, which its connection's queue of
control frames (256) always takes. What the machine says back as it
squares what it knew with that (up to a frame for each dial, and what it
asked again) waits its turn in its own queue rather than counting as
the relay not reading; a relay that takes none of it for 30 s isn't, and
the connection ends.

What the relay says of an address (`Arrived`, `Proved`, `Pong`) is for
counting limits by and for finding a direct path: never for
deciding who someone is. An address it lies about is only tried: it
becomes a path only if the other end answers there the challenge sent
there, under the two ends' own key.

**Limits**. Every number is in the relay's limits file (TOML). The
file is looked at every 2 s, and a change is in force once two looks
running found the same text, so a file caught half written is never
taken for what it will say; one that can't be used leaves the limits as
they were. What the file leaves out of a key's limits is unlimited, and
so is a relay without one. The relay's own limits and a range's never
are: keys cost nothing to make, so without them
one address, or a few, could make keys, prove them and take every
slot, or hold slots with handshakes they never finish.

A connection is counted in every **range** it comes from: an IPv4
address; or, for IPv6, its /64, its /56 (one home) and its /48 (one
site, or a tunnel's block), so a home or a block counts as one however
many of its addresses it uses. IPv4 isn't
counted by /24: a /24 is often shared by unrelated customers, and many
IPv4 addresses cost an attacker money, so what many addresses can take
is bounded by the relay's own limits instead (its handshake rate, and
the fair share below).

| Range | Unproved | Proved | New a second, at once |
|---|---|---|---|
| `[address]` (an IPv4 address or an IPv6 /64) | 16 | 256 | 32, 64 |
| `[ipv6_56]` | 32 | 256 | 64, 128 |
| `[ipv6_48]` | 64 | 512 | 128, 256 |

These defaults are what one network needs, not what a relay is sized for
(of the default 1024, an address or a home holds at most a quarter, a
block a half), so a bigger relay keeps them unless its file says.
Everything the relay takes in all defaults in proportion to its
connections (`[relay] connections`, 1024 when left out), so a relay
sized for a bigger machine by that number alone gets the rest in
proportion, and nothing assumes 1024: it starts at most a quarter of
its connections new a second and as many at once, lets a quarter be
unproved at once (each never less than one address may, by its
`[address]` limits), tells at most a sixteenth at once that they are
turned away (at least 4), and remembers at most 64 ranges for each
connection (`[relay] ranges`; never fewer than 3 for each, so every
range that holds one is remembered). It is **nearly full** once it holds
`nearly_full_percent` of its connections (75); from then on a range
that holds its **fair share**, its connections divided by `fair_shares`
(16, so 64 of 1024), unproved or proved, takes no more.

**How a new connection is let in.** Every decision is made at once,
under one lock, so two arriving together never pass a limit together.
It counts only once its address answered from there (over QUIC a retry
first; over TCP its handshake). It is asked, without anything changing:

1. whether each of its ranges has room in its rate (a range not
   remembered has);
2. whether there is room for it: if the relay holds as many
   connections as it takes, or as many unproved as it takes, an
   unproved connection of a range with more unproved than this one's is
   ended to make room, looking first at the ranges with the most: one
   that has waited 2 s (time for an honest one to prove its key), or,
   of a range holding its fair share of the unproved (`[relay]
   unproved` over `fair_shares`: 16 of 256) or more, its oldest whatever
   its age, since a range at its share loses its protection to any
   range with fewer; with none to end, and only its connections full,
   the place quiet longest of a range holding more than its fair share
   of the relay's connections is ended (a
   machine that moved gets back to its place through a flood of quiet
   places, and a range can't cycle its own, being at its share once the
   relay is nearly full); and otherwise it is turned away. Then the
   fair share of each of its ranges once the relay is nearly full, and
   each one's unproved;
3. whether its ranges can be remembered;
4. whether the relay's own rate has room for it: while the rate holds
   more than a quarter of its burst, any; after, only for a range that
   drew no more than its share of the rate lately (the rate and its
   burst divided by `fair_shares`), so what is left goes to the ranges
   that drew less.

Only one that passes all four changes anything: it ends what it made
room by ending, if anything, is remembered in its ranges, and takes
from their rates and the relay's. So nothing turned away uses up any
range's or the relay's rate, or is remembered, and the relay's rate
counts the TLS handshakes it does: those it takes, and those it tells
(below).

**What holds.** No range holds more than its own limits, and once the
relay is nearly full none holding its share takes more; nothing that
proved a key and is there is ever cut, and connections that never prove
one hold at most `[relay] unproved` slots and give one up to any range
with fewer: at once if their range holds its share of the unproved,
after 2 s if not. A quiet place holds its slot until it ends, counted
as proved. A range's share of a pool of W slots is W over `fair_shares`, and
never less than 2, so a range holding one (one machine's honest
attempt) keeps its 2 s at any size. Keeping a newcomer out without
proving a key so takes at least ⌈(W−h)/(s−1)⌉ ranges each holding s−1
(s the share, h what the newcomer's own range already has unproved), each
starting them again within 2 s: about W/2 new connections a second in
all. With the defaults (W = 256, s = 16) that is 18 ranges for a range
holding none and 17 for one already holding one, about 130 a second; on
a relay of 64 connections (W = 16, s = 2), 16 and 15, 8 a second. While that
lasts, a newcomer that can't wait is turned away busy. The share is
judged at an address's widest range alone (its /48, for IPv6), as the
pool counts it: where an ISP gives each home a /56 of one /48, those
homes share one share, so one holding many unproved strips its
neighbours' unproved connections of their 2 s (never of a proved one).
Judging it at each level instead would protect the neighbours, but a
/48 spreading over its /64s would then keep every unproved connection
protected under its own limits, which is the cheaper attack. That
bounds what few ranges take, not what many do:
with the defaults, taking every slot still takes 7 IPv4 addresses
(three holding 256 until the relay is nearly full, four holding 64), or
6 /48s (two holding 768, four holding 64), within about 10 s at their
rates, since keys cost nothing to make, and holding them takes no word
for the silence and the grace a quiet place is kept for. One shared IPv4 address (an
office's NAT, or a carrier's that many households share) may hold up to
256 proved connections (about 64 people at four connections each: a
daemon, the app and two `yori attach`) while the relay has room, 16
starting at once and 32 new a second; once the relay is nearly full it
takes more only while it holds fewer than its share (64), and nothing
is promised once the relay is full. Past any of these the next is
turned away, saying which.

**Telling one turned away.** Over QUIC, by QUIC's own refusal
(`CONNECTION_REFUSED`), which costs the relay one packet and carries no
reason. Over TCP, by `503 Service Unavailable` to its request, after its
TLS, with a header of the relay's own saying why
(`Yori-Relay-Turned-Away: busy`, `too-fast` or `nearly-full`). That is a
TLS handshake, so it is told only if, asked without anything changing,
the refusals being told have room for it (below), its widest range may
be told one more (at most 2 at once, 2 a second and 4 at once after a
quiet time), and the relay's rate has room for it as for an arrival (4,
above); all decided under the same lock as its arrival, and only then is
its range remembered, its place held, the rate spent and room made. So
only a connection taken, or a refusal told, spends any rate or is
remembered; every refusal told counts against the relay's rate; one
turned away because that rate had no room is never told over TCP (it
is closed without a word); and one range past its own rate can't use
the relay's up by asking to be told. Each is told within 3 s, and the
relay tells at most `[relay] telling` at once, from everyone. Those are
shared fairly, counting each range's refusals in all: when they are
full, one from a range told fewer than another ends a refusal of a range
told more. First, one no longer protected: whose TLS ClientHello hasn't
come yet, at any age, or came over a second ago. Only if there is none,
one of a range told all it may at once (2), which loses its protection
only to a range told none, never for the two to change places. A
newcomer is closed without a word when there is no such refusal to end:
for instance when its range is told as many as any other (so 64 ranges
each told one, under way, keep a range told none untold), or when it is
told one and the only others told more are pairs under way (so 31 ranges
each told two under way, and any one more, keep any range already told
one untold). So an honest refusal under way (two machines behind one address
refused together, say) is never cut while one that said nothing could be
instead; connections that hold their refusals open saying nothing, from
however many ranges, never keep a range told fewer from being told; and
holding every place among those told with refusals that send their
ClientHello and stall takes a range for each place (64 ranges, and 64
ClientHellos a second, with the defaults), during which other refused
machines are closed without a word. A machine says what the relay's word
over TCP said (`Busy`, `TooFast`, `NearlyFull`, below), never a network that
lets nothing out; a `503` without that header isn't the relay's.

| Setting | Counts | Past it |
|---|---|---|
| `[key] bytes_per_second`, `burst_bytes` | What a key sends, over all its connections: 64 bytes for each packet and each control frame, and a packet's own bytes (a token bucket; at least 1200 a second) | What it sends waits (the relay reads nothing more of that connection until they may pass; past what the transport keeps, the oldest are dropped, as a network drops them). The connection and its dials stay. `Limiting` is sent. |
| `[key] machines` | The keys it has dials to at once | `NotDialed(TooManyMachines)` |
| `[key] connections` | Its connections at once, quiet places among them | The key's longest-quiet place ends and the new connection takes its slot, when ending its quiet places makes room (with the count lowered below what the key holds, none ends); else `Refused(TooManyConnections)`. Asked after its ranges' `proved`, so a connection refused for those ends no quiet place. |
| A range's `handshakes_per_second`, `handshake_burst` | The new connections taken from it | Turned away, told it comes too fast |
| A range's `unproved` | Its connections that haven't proved a key yet, at once; one that proves a key stops counting | Turned away, told the relay is busy |
| A range's `proved` | Its connections that proved a key, at once, quiet places among them | `Refused(TooManyFromAddress)`; but a take-over of a place whose holder is counted in that range takes its holder's slot there with the place, so a machine whose NAT gave it another port gets back to its own place (#243) |
| `[relay] handshakes_per_second`, `handshake_burst` | The connections the relay takes and the refusals it tells over TCP; shared fairly once below a quarter of the burst | Turned away, told the relay is busy over QUIC, closed over TCP |
| `[relay] connections` | Every connection there, from anyone, proved or not, quiet places among them | Room made by ending an unproved one, as above, or, with none, the place quiet longest of a range over its fair share; or turned away, told the relay is busy |
| `[relay] unproved` | Every connection there that hasn't proved a key | Room made by ending an unproved one, as above, or turned away, told the relay is busy |
| `[relay] nearly_full_percent`, `fair_shares` | When the relay is nearly full, the slots (unproved or proved) each range of a new connection holds | Turned away, told the relay is nearly full |
| `[relay] ranges` | The ranges remembered | Turned away, told the relay is busy |
| `[relay] telling` | The refusals told over TCP at once | Room made as above, or closed without a word |

No limit ever ends a connection whose holder is there and proved a key.
One still unproved (or refused at its proof and closing) may be ended to
make room, as above, and so may a quiet place of a range over its fair
share, or of the new connection's own key.

A range remembered that comes to hold nothing is put in a queue by when
it may be forgotten (once its rates are owed nothing), and forgotten
then: every 100 ms the relay takes what is due, at most four times what
its rate could have remembered since (3 ranges for each handshake, each
looked at once when it holds nothing and again if its rates were still
owed), and at least 1024. So forgetting keeps up with remembering at any
size, no range is looked at before it is due, and a sweep's work is
bounded by the relay's own rate. A key's use is kept after its last
connection while its bytes are owed (its burst not yet whole again), and
forgotten at the relay's next look at its keys after that, once a minute.

**Silence.** Either end gives up a connection it has heard nothing on for
30 s; the relay keeps its place for its grace ("When a holder goes",
above).

**What a relay logs**: counts (connections, keys listened for, dials,
packets and bytes passed, held back, dropped, quiet places, turned away,
and of those turned away how many with the relay full, with their
address's unproved full, with their address too fast, with the relay
starting all it may, with their address holding its share, with the
relay remembering all the addresses it may and with the relay's unproved
full; unproved and quiet places ended to make room, places taken over,
places ended by `Leaving`, quiet places ended for their key's returning
listener, quiet places ended for a new connection of their key, and
frames of kinds the relay doesn't know, from machines holding their
places, each answered `NotUnderstood` and none logged on its own) and
what became of its limits and certificate files (its own new pin, when
a renewed certificate's key is new). Never a key, a fingerprint or an
address of anyone who reached it.
