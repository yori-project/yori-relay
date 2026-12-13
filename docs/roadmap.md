# Roadmap: the relay

What is still to be built in the relay, milestone by milestone. The
milestones already done stay in the project's history.
A task that changes more than one repository is in the roadmap of each:
the daemon and the app keep their own.

## M8: Anywhere, and the cloud tier (optional for users)

Reshaped by the owner on 2026-11-17. The base app keeps working with no
account and no cloud, through the person's own network. The hosted parts
are an optional tier, built into the app (no separate download), and none
of them is trusted with content: **the cloud stores and delivers; it never
vouches for a key.** Whatever grants trust is signed by a device the
person already trusts, or confirmed by a code on both screens.

### M8c: The cloud tier (gate to come)

Accounts (sign-in, the plan), a relay without limits for an account, a
person's devices listed and signed by their own devices (never by the
service), invite links, and which of your machines are online. Replaces
the earlier plan's device certificates signed by the service, which would
let a compromised service vouch for a key.

### M8f: Forwards ([gate](gates/M8f.md), locked 2026-12-11)

A machine's port opened in its owner's browser on another device, on a
connection of its own that a relay passes like any other. The daemon's
part and the app's are in their own roadmaps.

What a machine and a relay say to each other doesn't change (the gate's
Q1 and Q2), and neither does the relay's limits file. One transport task
was added during build (the gate's Open during build, row 1):

- **T8f.1:** QUIC transport congestion window between a machine and a
  relay, so carried connections aren't held back by a small outer CUBIC
  window while real congestion still backs off ([design](designs/relay-window.md)).

## M9: Release

- Signed auto-update, packaging for macOS, Linux, Windows.
- Security review of every network path.

### M9d: Versioning and compatibility ([gate](gates/M9d.md), locked 2026-12-09)

The relay protocol follows the flow every Yori protocol follows: Protocol
Buffers, in a protocol major settled when a connection opens, with the
protocol of `yori-relay-protocol` 0.1.0 kept as legacy so the deployed relay
and every machine on Yori 0.1.1 keep working.

- **T9d.1j1:** `yori-relay-protocol` in major 1 and legacy, both ends;
  the relay on it; `yori-schema`'s check in `just check` and the release's
  baseline step ([design](designs/versioning.md)).
