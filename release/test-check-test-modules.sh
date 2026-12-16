#!/usr/bin/env bash
# release/check-test-modules.sh finds a test file that its group's main.rs does not declare (#2945). Real temp trees.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-testmods-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  ok  $1"; }
bad() { echo "FAIL  $1" >&2; fails=1; }
g="$work/proto/c/tests/group"
mkdir -p "$g"
printf 'mod one;\n' > "$g/main.rs"
: > "$g/one.rs"
if "$here/check-test-modules.sh" "$work" > "$work/out" 2>&1; then ok "passes a declared file"; else bad "failed a declared file: $(cat "$work/out")"; fi
: > "$g/two.rs"
if "$here/check-test-modules.sh" "$work" > "$work/out" 2>&1; then bad "did not notice an undeclared file"; else ok "notices an undeclared file"; fi
if grep -qF "add 'mod two;'" "$work/out"; then ok "names the missing line"; else bad "message: $(cat "$work/out")"; fi
[ "$fails" -eq 0 ] || exit 1
echo "test-check-test-modules: all passed"
