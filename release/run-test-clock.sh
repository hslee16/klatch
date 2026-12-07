#!/usr/bin/env bash
# Run the tests that need the test-clock build, from release/test-clock.list (#2447), the one list the gate and CI share.
# Stops at the first failure. No arguments.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
list="$here/test-clock.list"
lines="$(awk '/^--/ { print }' "$list")"
[ -n "$lines" ] || { echo "run-test-clock: no tests in $list" >&2; exit 1; }
cd "$here/../proto"
while IFS= read -r line; do
  echo "== cargo test -p klatch --features test-clock --locked $line"
  # a list line is a set of arguments, split on spaces on purpose
  # shellcheck disable=SC2086
  cargo test -p klatch --features test-clock --locked $line < /dev/null
done <<< "$lines"
