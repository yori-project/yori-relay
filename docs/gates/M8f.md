# Gate M8f: Forwards (the relay)

Status: **Locked** (2026-12-11)
Owner sign-off: Matthew Hammond, 2026-12-11 (locked)

See [../stage-gates.md](../stage-gates.md) for how gates work.

## Goal

A machine's port is opened in its owner's browser on another device,
from anywhere: the daemon and the app build that, on a connection of its
own between the two device keys, beside the one that carries the
terminals. A relay passes that connection's packets as it passes every
connection's, without reading them. This gate settles the relay's part:
nothing to build, the relay passing a forward as it passes any
connection (`In scope` was amended 2026-12-12 for `T8f.1`; see
[Changes to locked answers](#changes-to-locked-answers)).

## In scope

- No roadmap task: the relay builds nothing for forwards (Q1, Q2) —
  amended 2026-12-12 for `T8f.1` (see
  [Changes to locked answers](#changes-to-locked-answers)).
- Built and tested as for a relay on a server on the internet, which
  others reach and may use at its operator's cost (the owner,
  2026-12-11: the test relay is on the tailnet only while there is no
  server yet).

## Explicitly out

- Any change to what a machine and a relay say to each other (Q1).
- The hosted relay's limits: the cloud tier's (M8c).
- Public addresses on a relay's name: the relay never reads what it
  passes, nor decides who may connect.

## Questions

### Q1. Does the relay protocol change?

- **Proposal:** no. A forward connection is a QUIC connection between two
  device keys like any other: dialed through the listener's place, its
  packets passed unread. A relay of every release of major 1, and
  legacy's, carries it.
- **Alternatives:** A) a mark on a dial saying its traffic is bulk, for
  the relay to send it after the rest (tells the relay a little more about
  what passes, and Q2 makes it unneeded).
- **Owner's answer:** as proposed (2026-12-11).
- **Proven by:** `just released`: a forward through relays of published
  releases.

### Q2. When a relay's operator sets a key's byte rate, who waits?

Today a key's connections share one bucket: once a forward has used the
key's rate, the next packet of the same key's terminal connection waits
too, so a forward through a relay with a rate set slows typing.

- **Proposal:** the key's rate is shared among its connections that are
  sending, fairly: a connection that sends less than an equal share of the
  key's rate never waits, and what it leaves goes to the others, so a
  forward through a rate-limited relay takes everything but what the
  terminals use, and the terminals never wait on it. The key's total stays
  as the limits file says. Under the same lock and cost as today (every
  relayed packet takes it): no walk over a key's connections per packet.
- **Alternatives:** A) one bucket per key, as today (a forward slows the
  key's terminals wherever a rate is set). B) a rate per connection (a key
  with many connections gets many rates).
- **Owner's answer:** not built (2026-12-11): "don't worry about user set
  limits". A rate is the operator's choice, and with one set a forward
  shares it with the key's terminals as any connection does today.
- **Proven by:** nothing: not built.

### Q3. Does a relay limit bytes by default?

- **Proposal:** no, as today: a relay with no limits file, or one whose
  `[key]` leaves `bytes_per_second` out, passes every key's packets as
  fast as it can. A rate is the operator's choice, for a relay others use
  at its operator's cost (keys cost nothing to make, and a relay passes
  any key's packets). The hosted relay's numbers are the cloud tier's
  question.
- **Alternatives:** A) a default rate (slows every owner who runs a relay
  for their own machines, for a protection they can set in one line).
- **Owner's answer:** as proposed (2026-12-11).
- **Proven by:** the existing limits tests.

## Acceptance

The stage is done when all of these hold:

- [x] Docs updated: the glossary (forward, port), in the lock commit;
      `docs/protocol.md`, the QUIC transport's congestion window
- [x] T8f.1: the QUIC transport between a machine and a relay starts
      with a window big enough for carried connections and recovers a
      reduced window on clean acknowledgements (`just check`,
      `just released`)
- [ ] Owner demo: the daemon's gate's demo, through a relay

## Open during build

Questions found while building. Each one blocks the work that depends on it.
The recommendation is the right option, never the built one
([../stage-gates.md](../stage-gates.md), "What a good recommendation
looks like"); what was built while waiting goes in its own column.

| # | Question | Options and recommendation | Built meanwhile | Raised by / date | Owner's answer |
|---|---|---|---|---|---|
| 1 | A relayed forward's speed: each QUIC connection between a machine and a relay (both ends, set up by `yori-relay-protocol`'s transport) uses quinn's default CUBIC congestion controller from a small starting window (about 12 KiB, roughly 10 packets) and grows it only while the connection is kept full. A forward's end-to-end QUIC connection runs a yielding delay-based congestion controller so it yields to terminals and everything else on the path. When carried datagrams wait even a few milliseconds behind the outer connection's small congestion window or pacer, the forward reads that hold-up as path queuing and backs off; the outer connection is then no longer full and never opens its window, so a relayed forward sometimes crawls at 1 to 4 Mbit/s for 5 to 20 s on a 20 Mbit/s link (seen in 5 of 16 runs; a trial with a 1 MiB starting window took crawls from 4 of 8 runs to 0 of 8 with no wire change). On a long-lived connection, isolated losses or a brief outage also shrink CUBIC's window and leave it stuck while low-rate traffic keeps the connection application-limited. | A) **Release `yori-relay-protocol` and `yori-relay` with a QUIC transport congestion controller that starts at a 1 MiB window and lets clean acknowledgements grow a reduced window back up to it even while application-limited, while still running CUBIC's loss backoff and pacing on congestion (no wire change; every release of major 1 and legacy keeps working in any order of updates).** B) Accept that a relayed forward sometimes crawls for 5 to 20 s. **Recommended: A.** | — | M8f, 2026-12-11 | A: a release of the relay protocol and the relay (2026-12-12). |

## Changes to locked answers

| Q | Was | Now | Date | Why |
|---|---|---|---|---|
| In scope | No roadmap task: the relay builds nothing for forwards (Q1, Q2). | One roadmap task (`T8f.1`): the QUIC transport's congestion window between a machine and a relay (Open during build, row 1). Q1 still holds: no change to what a machine and a relay say to each other. | 2026-12-12 | Owner's answer to Open during build row 1 (A): a relayed forward's yielding controller backed off behind the outer QUIC connection's small default CUBIC window and kept it from opening. |
