# The relay's own recipes and rules, named for it, imported by its
# justfile (which gives them their plain names) with the shared parts.

# The relay, its protocol, its program and its end-to-end test reach no
# machine's code (only-the-relay-protocol), and its program is linted on
# its own, warnings denied, without the features only tests turn on.
# The relay's rules, which its `check` runs.
relay-rules: (only-the-relay-protocol "yori-relay") (only-the-relay-protocol "yori-relay-protocol") (only-the-relay-protocol "yori-relay-program" "yori-relay") (only-the-relay-protocol "yori-relay-end-to-end" "yori-relay") zig-stand-alone relay-schema-check
    cargo clippy --locked -p yori-relay-program -- -D warnings

# The schema tool, `yori-schema`, at the version this repository pins: the
# published program, installed by `cargo install --locked
# yori-schema@<version>`, never built from another repository's files. It
# runs in the folder of `schemas.toml`, which says what it reads and writes.
schema_version := "0.1.1"

# Fail unless the installed `yori-schema` is the pinned version.
[private]
relay-schema-tool:
    @cargo install --list | grep -qx 'yori-schema v{{schema_version}}:' || { echo "yori-schema {{schema_version}} isn't installed: cargo install --locked yori-schema@{{schema_version}}" >&2; exit 1; }

# The relay protocol's schemas, each change since the last release an
# addition within its major, no capability removed, and the generated code
# what they make.
# Check the protocol's schemas against the last release's.
relay-schema-check: relay-schema-tool
    yori-schema check

# Write the code generated from the protocol's schemas and its capability
# registry (`yori-schema generate`).
# Generate the code of the protocol's schemas.
relay-protos: relay-schema-tool
    yori-schema generate

# At each release, before its tag: the schemas and the registry as they
# are become the baseline every later change is checked against
# (`yori-schema baseline`, which writes nothing if the check refuses).
# Record this release's schemas as the baseline.
relay-schema-baseline: relay-schema-tool
    yori-schema baseline

# A release's check of the schemas, run by the release workflow for each
# tag and by hand to rehearse one before tagging: this tree's schemas
# against the baseline of the release tag `previous` (`yori-schema check`:
# every change since an addition within its major, no capability removed),
# then this tree's own baseline what its schemas make, as `just
# schema-baseline` in the release commit leaves it. A `previous` with no
# baseline, from before Protocol Buffers, or none given, is an empty
# baseline. It runs on a copy of the schema files, so the tree is never
# changed.
# Check this tree's schemas as the release after tag `previous`.
relay-schema-release previous="": relay-schema-tool
    #!/usr/bin/env bash
    set -euo pipefail
    tree="$PWD"
    previous='{{previous}}'
    released=crates/relay-protocol/released
    if [ -n "$previous" ]; then
        git rev-parse --quiet --verify "$previous^{commit}" >/dev/null || { echo "no commit $previous" >&2; exit 1; }
    fi
    copy="$(mktemp -d)"
    trap 'rm -rf "$copy"' EXIT
    tar -c schemas.toml crates/relay-protocol/proto crates/relay-protocol/capabilities.toml \
        crates/relay-protocol/src/major_one/wire crates/relay-protocol/src/capability.rs "$released" | tar -x -C "$copy"
    cd "$copy"
    mv "$released" own-baseline
    mkdir -p "$released"
    if [ -n "$previous" ] && git -C "$tree" cat-file -e "$previous:$released/descriptors.binpb" 2>/dev/null; then
        echo "checked against $previous's baseline"
        git -C "$tree" archive "$previous" "$released" | tar -x
    else
        echo "checked against an empty baseline: ${previous:-no tag} before has none"
        : > "$released/descriptors.binpb"
        printf 'capability = []\n' > "$released/capabilities.toml"
    fi
    yori-schema check
    yori-schema baseline
    if ! diff -r own-baseline "$released" >/dev/null; then
        echo "this tree's baseline isn't what its schemas make: run \`just schema-baseline\` in the release commit" >&2
        exit 1
    fi

# Fail if `root` reaches any Yori crate but itself, the relay protocol and
# `also` (if given), through a normal, build or dev dependency alike: the relay,
# the contract and the relay's program depend on no machine's code, not even in
# their tests. `cargo tree` builds nothing.
only-the-relay-protocol root also="":
    cargo tree --locked -e normal,build,dev --prefix none -f '{p}' -p {{root}} | awk '/^yori-/ && $1 != "{{root}}" && $1 != "yori-relay-protocol" && $1 != "{{also}}" { print "{{root}} reaches " $1; found = 1 } END { exit found }'

# The relay's own tests against what people run: the daemons of release
# 0.1.0 and the latest through this build's relay, and this build's machine
# end against the relay's release 0.1.0, each fetched and checked
# (`crates/relay-end-to-end`). They fetch, so `cargo test` ignores them and
# this runs them.
# The relay against released daemons, and released relays.
relay-released: zig
    scripts/capped.sh scripts/with-test-yori.sh cargo nextest run --locked --run-ignored only -E 'package(yori-relay-end-to-end)'

# The relay's program for x86_64 and aarch64 Linux, musl, with the pinned
# Zig as C compiler (and x86_64's linker), left where cargo builds it,
# target/<arch>-unknown-linux-musl/release/ (scripts/static-builds.sh).
# The first time, rustup fetches each target's standard library.
# Build the static Linux yori-relay.
relay-server-builds: zig
    scripts/static-builds.sh yori-relay-program
