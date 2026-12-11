# Gate M8f: Forwards (the relay)

Status: **Preparing**
Owner sign-off: _(none yet)_

See [../stage-gates.md](../stage-gates.md) for how gates work.

## Goal

A machine's port is opened in its owner's browser on another device,
from anywhere: the daemon and the app build that, on a connection of its
own between the two device keys, beside the one that carries the
terminals. A relay passes that connection's packets as it passes every
connection's, without reading them. This gate settles the relay's part:
that a forward through a relay never makes a terminal's packets wait.

## In scope

- Roadmap task: **T8f.5**, a key's byte rate shared fairly among its
  connections.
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
- **Owner's answer:**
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
- **Owner's answer:**
- **Proven by:** a relay test: a key's bulk connection at its rate, and
  the same key's light connection's packets passed with no wait.

### Q3. Does a relay limit bytes by default?

- **Proposal:** no, as today: a relay with no limits file, or one whose
  `[key]` leaves `bytes_per_second` out, passes every key's packets as
  fast as it can. A rate is the operator's choice, for a relay others use
  at its operator's cost (keys cost nothing to make, and a relay passes
  any key's packets). The hosted relay's numbers are the cloud tier's
  question.
- **Alternatives:** A) a default rate (slows every owner who runs a relay
  for their own machines, for a protection they can set in one line).
- **Owner's answer:**
- **Proven by:** the existing limits tests.

## Acceptance

The stage is done when all of these hold:

- [ ] T8f.5's design in `docs/designs/` reviewed before it was built
- [ ] The relay test of Q2 passes; `just released` passes
- [ ] Docs updated: the glossary (forward), the relay's README ("Its
      limits": how a key's rate is shared)
- [ ] Owner demo: the daemon's gate's demo, through a relay with a rate
      set

## Open during build

Questions found while building. Each one blocks the work that depends on it.
The recommendation is the right option, never the built one
([../stage-gates.md](../stage-gates.md), "What a good recommendation
looks like"); what was built while waiting goes in its own column.

| # | Question | Options and recommendation | Built meanwhile | Raised by / date | Owner's answer |
|---|---|---|---|---|---|

## Changes to locked answers

| Q | Was | Now | Date | Why |
|---|---|---|---|---|
