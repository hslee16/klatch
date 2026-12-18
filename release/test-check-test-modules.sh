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
# A crate with `autotests = false` (tests/groups/): every tests/*.rs is a [[test]] target or a module of one group root.
k="$work/proto/k"
mkdir -p "$k/tests/groups"
printf '[package]\nautotests = false\n[[test]]\nname = "g"\npath = "tests/groups/g.rs"\n[[test]]\nname = "alone"\npath = "tests/alone.rs"\n' > "$k/Cargo.toml"
printf '#[path = "../one.rs"]\nmod one;\n' > "$k/tests/groups/g.rs"
: > "$k/tests/one.rs"
: > "$k/tests/alone.rs"
rm "$g/two.rs"
check() { "$here/check-test-modules.sh" "$work" > "$work/out" 2>&1; }
refuses() { # name, the text the message must hold
  if check; then bad "did not notice $1"; elif grep -qF -- "$2" "$work/out"; then ok "notices $1"; else bad "message for $1: $(cat "$work/out")"; fi
}
if check; then ok "passes grouped and standalone files"; else bad "failed a grouped crate: $(cat "$work/out")"; fi
: > "$k/tests/lost.rs"
refuses "a test file in no group" "tests/lost.rs is not run"
rm "$k/tests/lost.rs"
printf '#[path = "../one.rs"]\nmod one;\n#[path = "../alone.rs"]\nmod alone;\n' > "$k/tests/groups/g.rs"
refuses "a file that runs twice" "tests/alone.rs runs 2 times"
printf '#[path = "../one.rs"]\nmod one;\n' > "$k/tests/groups/g.rs"
: > "$k/tests/groups/orphan.rs"
refuses "a group root with no [[test]] target" "tests/groups/orphan.rs has no [[test]]"
[ "$fails" -eq 0 ] || exit 1
echo "test-check-test-modules: all passed"
