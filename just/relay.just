# The relay's own recipes and rules, named for it, imported by its
# justfile (which gives them their plain names) with the shared parts.

# The relay, its protocol, its program and its end-to-end test reach no
# machine's code (only-the-relay-protocol), and its program is linted on
# its own, warnings denied, without the features only tests turn on.
# The relay's rules, which its `check` runs.
relay-rules: (only-the-relay-protocol "yori-relay") (only-the-relay-protocol "yori-relay-protocol") (only-the-relay-protocol "yori-relay-program" "yori-relay") (only-the-relay-protocol "yori-relay-end-to-end" "yori-relay") zig-stand-alone
    cargo clippy --locked -p yori-relay-program -- -D warnings

# Fail if `root` reaches any Yori crate but itself, the relay protocol and
# `also` (if given), through a normal, build or dev dependency alike: the relay,
# the contract and the relay's program depend on no machine's code, not even in
# their tests. `cargo tree` builds nothing.
only-the-relay-protocol root also="":
    cargo tree --locked -e normal,build,dev --prefix none -f '{p}' -p {{root}} | awk '/^yori-/ && $1 != "{{root}}" && $1 != "yori-relay-protocol" && $1 != "{{also}}" { print "{{root}} reaches " $1; found = 1 } END { exit found }'

# The relay's own test against the daemons people run: release 0.1.0's and
# the latest's, fetched and checked (`crates/relay-end-to-end`). It fetches,
# so `cargo test` ignores it and this runs it.
# The relay against released daemons.
relay-released: zig
    scripts/capped.sh scripts/with-test-yori.sh cargo nextest run --locked --run-ignored only -E 'package(yori-relay-end-to-end)'

# The relay's program for x86_64 and aarch64 Linux, musl, with the pinned
# Zig as C compiler (and x86_64's linker), left where cargo builds it,
# target/<arch>-unknown-linux-musl/release/ (scripts/static-builds.sh).
# The first time, rustup fetches each target's standard library.
# Build the static Linux yori-relay.
relay-server-builds: zig
    scripts/static-builds.sh yori-relay-program
