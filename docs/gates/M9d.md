# Gate M9d: Versioning and compatibility, the relay

Status: **Locked** (2026-12-09)
Owner sign-off: Matthew Hammond, 2026-12-09

See [../stage-gates.md](../stage-gates.md) for how gates work.

## Goal

The relay protocol follows the same versioning flow as every other Yori
protocol, so the relay and the machines that use it can each be updated
whenever they like. A machine on any release of a protocol major works with
a relay on any release of that major, in both directions, and the relay
deployed today keeps serving every machine until the next major. A change
to the protocol that isn't an addition within its major fails `just check`
before it can be released.

## In scope

- Roadmap tasks: T9d.1j1 (the protocol crate in major 1, with both
  speakers, and the relay on it).

## Explicitly out

- The relay client inside Yori's daemon: built in the daemon's own
  repository, on the published crate.
- What the relay does: who may connect, limits, places and take-overs are
  unchanged. Only how its messages are encoded and how a protocol is agreed
  changes.
- Dropping the relay's legacy protocol: that waits for a later release of
  its own.

## Questions

### Q1. How are the relay's messages encoded and versioned?

- **Proposal:** Protocol Buffers, generated from schemas checked into this
  repository, in a protocol major chosen when a connection opens. The
  protocol `yori-relay-protocol` 0.1.0 speaks, which the deployed relay and
  every machine on Yori 0.1.1 use, becomes the major before major 1, called
  **legacy**, and is frozen with golden bytes.
- **Alternatives:** A) Keep postcard and a version number in the first
  message (every change bumps the number, and both ends must agree on it).
  B) A self-describing encoding of our own (more to build and keep).
- **Owner's answer:** Protocol Buffers; the relay protocol follows the same
  flow as every Yori protocol, built now (2026-12-09).
- **Proven by:** the relay's tests of both majors at both ends, and Yori's
  scenario that runs machines on 0.1.1 and on the next release through the
  deployed relay and the new one.

### Q2. Which releases must work together?

- **Proposal:** compatibility follows the protocol major. Every release of
  major N works with every other release of N, in both directions and in
  any order of updates. A new relay and a new client also speak legacy, so
  the deployed relay and 0.1.1's machines keep working with them.
- **Alternatives:** A) A time window of supported releases (a rule people
  can't check against what they run).
- **Owner's answer:** compatibility follows the protocol major, with no
  time windows (2026-12-09).
- **Proven by:** as Q1.

### Q3. How are the rules enforced?

- **Proposal:** this repository runs the same schema tool as Yori's daemon,
  `yori-schema`, installed as the published crate at a pinned version. Its
  check is part of `just check`: a change to a schema that isn't an
  addition within its major, a capability removed within a major, and
  generated code that doesn't match its schema all fail. The release step
  checks a tag against the previous tag's baseline.
- **Alternatives:** A) A copy of the tool in this repository (two copies of
  one rule).
- **Owner's answer:** the same tool, as a published crate (2026-12-09).
- **Proven by:** `just check`, and the release workflow's baseline step.

### Q4. How is it released?

- **Proposal:** `yori-relay-protocol` is published first, as a final
  version (its API changes, so its minor moves), then the relay program is
  released and deployed; Yori's next release takes the crate from
  crates.io. Signed bytes and their labels never change.
- **Alternatives:** A) Pre-releases first (another round of publishing for
  each fix).
- **Owner's answer:** final versions directly, no pre-releases; a fault
  found afterwards ships as the next patch (2026-12-09).
- **Proven by:** the release, and Yori's scenario through the deployed
  relay.

## Acceptance

The stage is done when all of these hold:

- [ ] Each task's design in `docs/designs/` reviewed before it was built
- [ ] The relay's tests of both majors pass, `just check` is clean, and
      `just released` passes with the listener in legacy and in major 1
- [ ] Docs updated: `protocol.md`, `decisions.md` (D5 superseded, D33's
      names), `crates/relay-protocol/README.md`, `AGENTS.md`, the glossary,
      `architecture.md`, `docs/engineering/relay-testing.md`,
      `docs/engineering/releases.md`, the threat model
- [ ] Owner demo, once Yori's daemon has moved its relay client to the
      published crate: machines on 0.1.1 and on the next release work
      through the deployed relay and the new one, over QUIC and over TCP

## Open during build

Questions found while building. Each one blocks the work that depends on it.
The recommendation is the right option, never the built one
([../stage-gates.md](../stage-gates.md), "What a good recommendation
looks like"); what was built while waiting goes in its own column.

| # | Question | Options and recommendation | Built meanwhile | Raised by / date | Owner's answer |
|---|---|---|---|---|---|
| 1 | Should the `Majors` answer, which anyone can ask for before proving a key, name the relay's release? | Recommended: no, an empty release; the majors are enough to say which side to update, and a stranger learns nothing of the build. Or: the release, which helps someone running two relays tell them apart. | nothing | the design's review, 2026-12-09 | No: an empty release, majors only (2026-12-09). |

## Changes to locked answers

| Q | Was | Now | Date | Why |
|---|---|---|---|---|
