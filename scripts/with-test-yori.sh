#!/usr/bin/env bash
# Run a command as every recipe that runs tests runs it (the shared
# recipes run their tests through this script in every Yori repository):
#
#   scripts/with-test-yori.sh cargo nextest run
#
# Here it is given nothing: the relay's tests run no program of another
# repository, and start the relay's own program as cargo built it for
# them (`CARGO_BIN_EXE_yori-relay`, built before any test starts), never
# with a build of their own, so the command runs as it is.
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."
exec "$@"
