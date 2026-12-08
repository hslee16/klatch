#!/usr/bin/env bash
# release/check-test-clock.sh notices a gate or CI that stops using the shared test-clock list, and a test file with
# test-clock tests that the list does not name; release/run-test-clock.sh runs the list (#2447). Temp trees, a stub cargo.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-testclock-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  ok  $1"; }
bad() { echo "FAIL  $1" >&2; fails=1; }
r="$work/r"
tests="$r/proto/klatch/tests"
fresh() {
  rm -rf "$r"; mkdir -p "$r/release" "$r/proto/scripts" "$r/.github/workflows" "$tests"
  printf '#[cfg(feature = "test-clock")]\nfn a() {}\n' > "$tests/alpha.rs"
  printf '#![cfg(feature = "test-clock")]\n' > "$tests/beta.rs"
  printf '#[cfg(not(feature = "test-clock"))]\nfn c() {}\n' > "$tests/plain.rs"
  printf '# c\n\n--test alpha\n--test beta -- one_test\n' > "$r/release/test-clock.list"
  printf '# cargo test --features test-clock in a comment is fine\nrelease/run-test-clock.sh\n' > "$r/proto/scripts/gate"
  printf 'run: ../release/run-test-clock.sh\n' > "$r/.github/workflows/ci.yml"
}
run() { "$here/check-test-clock.sh" "$r" > "$work/out" 2>&1; }
expect_ok() { if run; then ok "passes: $1"; else bad "failed: $1: $(cat "$work/out")"; fi; }
expect_fail() { if run; then bad "did not notice: $1"; else ok "notices: $1"; fi; }
out_has() { if grep -qF -- "$1" "$work/out"; then ok "message has: $1"; else bad "message lacks '$1': $(cat "$work/out")"; fi; }

fresh; expect_ok "a consistent tree"
fresh; printf '#[cfg(feature = "test-clock")]\nfn g() {}\n' > "$tests/gamma.rs"
expect_fail "a test file with test-clock tests that the list does not name"; out_has "gamma"
fresh; printf '#[cfg(feature = "test-clock")]\nfn g() {}\n' > "$tests/gamma.rs"; printf 'not-run gamma @@ ticket 1\n' >> "$r/release/test-clock.list"
expect_ok "a test file excluded with a reason"
fresh; printf 'not-run plain @@\n' >> "$r/release/test-clock.list"; expect_fail "an exclusion with no reason"
fresh; printf 'not-run alpha @@ why\n' >> "$r/release/test-clock.list"; expect_fail "a test both run and excluded"
fresh; printf -- '--test missing\n' >> "$r/release/test-clock.list"; expect_fail "a list entry with no test file"; out_has "missing"
fresh; printf -- '--test alpha\n' >> "$r/release/test-clock.list"; expect_fail "a duplicate list entry"
fresh; printf -- '--lib\n' >> "$r/release/test-clock.list"; expect_fail "a list line that is not --test NAME"
fresh; printf '# nothing\n' > "$r/release/test-clock.list"; expect_fail "an empty list"
fresh; printf 'nothing\n' > "$r/proto/scripts/gate"; expect_fail "a gate that does not call the shared runner"; out_has "gate"
fresh; printf 'nothing\n' > "$r/.github/workflows/ci.yml"; expect_fail "a CI workflow that does not call the shared runner"; out_has "ci.yml"
fresh; printf 'cargo test -p klatch --features test-clock --test alpha\n' >> "$r/.github/workflows/ci.yml"
expect_fail "a test-clock command in CI outside the list"; out_has "ci.yml"
fresh; printf 'step x cargo test -p klatch --features test-clock --test alpha\n' >> "$r/proto/scripts/gate"
expect_fail "a test-clock command in the gate outside the list"; out_has "gate"

# the runner: one cargo call per list line, in proto/, and it stops at the first failure
fresh; mkdir -p "$work/shim"; cp "$here/run-test-clock.sh" "$r/release/"
# the stub's own expressions stay unexpanded here
# shellcheck disable=SC2016
printf '#!/bin/sh\necho "$(basename "$PWD"): $*" >> "%s/log"\ncase "$*" in *"$FAKE_FAIL"*) [ -n "$FAKE_FAIL" ] && exit 1 ;; esac\nexit 0\n' "$work" > "$work/shim/cargo"
chmod +x "$work/shim/cargo"
runner() { : > "$work/log"; FAKE_FAIL="$1" PATH="$work/shim:$PATH" "$r/release/run-test-clock.sh" > "$work/out" 2>&1; }
want='proto: test -p klatch --features test-clock --locked --test alpha
proto: test -p klatch --features test-clock --locked --test beta -- one_test'
if runner "" && [ "$(cat "$work/log")" = "$want" ]; then ok "the runner runs each line with the feature, in proto/"; else bad "runner calls: $(cat "$work/log") // $(cat "$work/out")"; fi
if runner "alpha"; then bad "the runner passed with a failing command"; elif [ "$(grep -c . "$work/log")" -eq 1 ]; then ok "the runner stops at the first failure"; else bad "runner went on: $(cat "$work/log")"; fi
printf '# nothing\n' > "$r/release/test-clock.list"
if runner ""; then bad "the runner passed with an empty list"; else ok "the runner fails on an empty list"; fi
exit "$fails"
