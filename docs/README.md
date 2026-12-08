# The relay's documentation

These docs are the source of truth for what Yori's relay is and how it is
built. Agents working on it read them before writing code and update them
in the same change when behaviour changes.

## Reading order

| Doc | Read it when |
|---|---|
| [stage-gates.md](stage-gates.md) | Always: no stage is built until the owner has grilled and locked its gate in [gates/](gates/README.md) |
| [designs/](designs/README.md) | Before building a task: its design, written and reviewed first ([designs/TEMPLATE.md](designs/TEMPLATE.md)) |
| [product.md](product.md) | Always first: what Yori is, the vocabulary, what's in and out of scope |
| [architecture.md](architecture.md) | Before changing how a relay runs, or adding a crate |
| [protocol.md](protocol.md) | Changing anything a machine and a relay say to each other |
| [threat-model.md](threat-model.md) | Changing what a relay sees, keeps or refuses |
| [roadmap.md](roadmap.md) | Picking up work: what the relay still has to build |
| [decisions.md](decisions.md) | Why a technology or rule was chosen; add an entry when you make a lasting choice |
| [engineering/standards.md](engineering/standards.md) | Always, before writing code |
| [engineering/testing.md](engineering/testing.md) | Always, before writing tests |
| [engineering/relay-testing.md](engineering/relay-testing.md) | Testing the relay: its layers of tests, its interface for tests, and where and how its tests run |
| [engineering/releases.md](engineering/releases.md) | Making or checking a release: the relay's files, its pipeline and how to check a build |
| [agents/](agents/issue-tracker.md) | Agents: the issue tracker, its triage labels, and where the glossary and decisions are |

How to run a relay, its certificate, limits and log, is the
[relay's README](../crates/relay/README.md#running-a-relay); each crate's
own README says what it holds.

## Status words

Until a locked gate confirms them, all docs are proposals.

Each doc starts with a status line:

- **Draft**: direction agreed, details may change.
- **Agreed**: build to it; changes need a decision entry.
- **Built**: describes shipped behaviour; keep it true.
