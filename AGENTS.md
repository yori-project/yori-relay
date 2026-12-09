# yori-relay: rules for agents

This repository is Yori's relay: `yori-relay`, the program, and
`yori-relay-protocol`, the contract it serves. Read `docs/README.md` and
`docs/product.md` before your first change, then the docs your task
touches.

## Before you start

0. **Check the gate.** Work only on a milestone whose gate in `docs/gates/`
   is **Locked** by the owner. No locked gate, no code (see
   `docs/stage-gates.md`). If the gate doesn't answer something you need,
   stop that piece of work, add the question to the gate's "Open during
   build" section, and ask the owner. Never assume.
1. Pick a task within that gate from `docs/roadmap.md`. One task, one
   branch, one pull request.
2. **Design it first.** Write `docs/designs/<task>.md` from
   `docs/designs/TEMPLATE.md` (states, formats, messages, promises, how it
   fails) and have it reviewed before any code (`docs/stage-gates.md`,
   step 4).
3. Find the tests that prove it in `docs/engineering/relay-testing.md`:
   the relay reached as a machine reaches it, frame by frame, and the
   program as people run it. Write or extend them first and see them fail.
4. Read `docs/engineering/standards.md` and `docs/engineering/testing.md`.

## Hard rules

- **Use the vocabulary in `docs/product.md`** in code, messages and docs.
  New concept → glossary entry in the same pull request.
- **The relay passes what it can't read, and decides nothing about who
  may connect.** Admission is each machine's daemon's, by the key proved
  in the TLS session inside. A relay refuses a machine only when its key
  proof fails, so nobody can take another machine's place, and at its
  limits; otherwise it relays (D33). It logs counts, never a key or an
  address.
- **Any daemon works with any relay of its protocol major, in any order
  of updates.** The major is settled when a connection opens, and a
  release also speaks the major before it. Within a major the protocol
  changes only by addition: a released field, kind or capability keeps its
  meaning, and the schema check in `just check` refuses anything else
  (`docs/protocol.md`, "Protocol majors"; D35). The protocol of release
  0.1.0 is **legacy**, frozen and held to its golden bytes: never change
  `crates/relay-protocol/src/legacy` or a golden file.
  `just released` runs this build's relay with daemons of published
  releases, which must keep working through it, and this build's machine
  end with the relay's published releases.
- **Clean implementation (D12).** Build from these docs. Don't copy code,
  text, names, icons or visual design from other products, and don't name
  other products in code or docs.
- **Permissive dependencies only (D11).**
- **Never touch the real setup.** Run everything with `YORI_HOME` set to a
  scratch directory (`mktemp -d /tmp/yori-XXXX`; keep the path short): a
  relay given no certificate keeps its key there. Tests run relays on
  `127.0.0.1` at ports the OS picks. Never connect to, signal or stop a
  relay or a daemon you didn't start.
- **Docs move with code.** A behaviour change updates the matching doc in
  the same pull request.
- **This repository stands alone.** It uses another repository only as a
  published package, a crate by its name and version or a released
  program, never by a path or link into its files: say what it needs in
  words. Its end-to-end test takes the daemons of published releases and
  the relay's own, and checks them itself; the schema tool, `yori-schema`,
  is the published program at the version `just/relay.just` pins.
- **Cite only what this repository holds**: its own gates, designs,
  roadmap tasks and decisions. A record that isn't here is restated in
  words, with its reason.

## Build and check

```sh
just build          # cargo build, after installing the pinned Zig (`just zig`)
just test           # unit and integration tests, in a capped scope on Linux
just quick          # while working: fmt, clippy and tests for the crates changed since main
just check          # fmt check, clippy -D warnings, tests, cargo deny, what each crate may reach, the schemas: once before merging
just released       # this build's relay with daemons of published releases, and its machine end with released relays, fetched
just protos         # the code generated from the relay protocol's schemas and capability registry
just schema-baseline   # at a release, before its tag: its schemas become the baseline the next is checked against
just schema-release <tag>  # what the release checks, rehearsed: these schemas as the release after <tag>
just server-builds  # the static Linux builds of yori-relay
just worktree ../yori-relay-<task> <branch> [base]   # a worktree for a task, ready to build at once
```

`just check` also holds the relay's crates to what each may reach: the
relay and its program depend on no Yori crate but the relay protocol,
which depends on none, and `yori-zig` reaches no Yori crate. And it runs
`yori-schema check`, which needs the pinned version installed: `cargo
install --locked yori-schema@0.1.1`.

**One integration test binary for each crate.** Every file in a crate's
`tests/` is a module of `tests/main.rs`: a new test file needs its `mod`
line there, or it isn't built. A test's name starts with its file's, so
one file's tests are `cargo nextest run -E 'package(yori-relay) &
test(/^listen::/)'` (`docs/engineering/testing.md`, "One test binary for
each crate").

**One worktree per task, made with `just worktree`.** It refuses a folder
that exists and starts a new branch from `base` (main when left out).
Every worktree keeps its own `target/` (never share `CARGO_TARGET_DIR`
between them: cargo goes by file times, and a shared one builds stale);
the pinned Zig in `~/.cache/yori/zig` and, with sccache installed, the
compiled dependencies are shared.

**Sharing the machine with another builder:** set
`NEXTEST_TEST_THREADS=4` (each, on 12 CPUs) so your tests don't take every
CPU (`docs/engineering/testing.md`, "Sharing the machine").

There are no CI or nightly workflows: before merging, `just check` once,
and `just released` when the change touches what a machine and a relay
say; every suite runs in the coordinator's soak
(`docs/engineering/testing.md`, "Where tests run").

**One build.** Every recipe and test runs what `just check` built, so
after an edit only what changed compiles. That holds only while every
cargo command asks for the same thing: select the whole workspace and
pick with `--bin`, `--test` or a nextest filter, never `-p` (it resolves
features for that package alone and builds everything it reaches again)
(`docs/engineering/testing.md`, "One build").

`cargo fmt --all` fixes formatting. The toolchain is pinned in
`rust-toolchain.toml`; cargo-deny, cargo-nextest, just and yori-schema,
at the pinned versions, come from
`cargo install --locked cargo-deny@0.20.2 cargo-nextest@0.9.151 just@1.45.0 yori-schema@0.1.1`.
sccache is recommended (`cargo install --locked sccache`): with it, every
cargo command compiles through it (`.cargo/config.toml`'s
`build.rustc-wrapper`; `YORI_SCCACHE=0` turns it off), so compiled
dependencies are shared by every worktree. Don't set `CARGO_INCREMENTAL`,
or any other `CARGO_*` variable, in a recipe: sccache hashes them into
every key, and every dependency then misses. cargo-sweep is recommended
too (`cargo install --locked cargo-sweep@0.8.0`): `just check` first
deletes the build files nothing has read for two days (`just sweep`).

## Done means

Tests pass, once: a test that passes only some runs is fixed, never
repeated into passing (`docs/engineering/testing.md`, "Where tests run").
`just check` is clean, docs are updated, and the pull request says what
changed for the people who run a relay and for the machines that use one,
and lists the tests that prove it. Commit messages: lowercase
conventional commits, one line.

## Agent skills

### Issue tracker

Issues live in GitHub Issues (`yori-project/yori-relay`, via `gh`); gates
and the roadmap still decide what gets built. See
`docs/agents/issue-tracker.md`.

### Triage labels

The five default labels: `needs-triage`, `needs-info`, `ready-for-agent`,
`ready-for-human`, `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: the glossary is `docs/product.md` (Vocabulary) and
decisions are `docs/decisions.md` (D-numbered). See
`docs/agents/domain.md`.
