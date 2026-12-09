# The relay's developer commands. `just` lists them.
#
# The recipes are in parts: just/workspace.just and just/zig.just, which
# every Yori repository shares (zig.just where a build uses the pinned
# Zig), and just/relay.just, the relay's own, named for it. This imports
# them and gives the relay's their plain names.

import "just/workspace.just"
import "just/zig.just"
import "just/relay.just"

alias build := workspace-build
alias test := workspace-test
alias released := relay-released
alias server-builds := relay-server-builds
alias protos := relay-protos
alias schema-baseline := relay-schema-baseline
alias schema-release := relay-schema-release

# Every recipe that compiles installs the pinned Zig first, which the
# static builds compile with.
[private]
before-build: zig

# No test starts a build of its own.
[private]
before-tests:

# The relay's rules (its schemas' check among them), then fmt, clippy,
# tests and cargo-deny over the whole workspace.
# Everything a pull request must pass: fmt, clippy, tests, cargo-deny, the relay's rules.
check: zig sweep relay-rules workspace-check
