#!/usr/bin/env bash
# proto/scripts/kani and proto/scripts/shuttle must not pass when they ran nothing (#2895). cargo is replaced by a PATH shim
# and the proofs directory by KANI_PROOFS_DIR; no model checker, loom or shuttle test is ever run. Temp dirs only.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
kani="$here/../proto/scripts/kani"
shuttle="$here/../proto/scripts/shuttle"
fails=0
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/empty" "$tmp/proofs" "$tmp/nolimit"
# the shim: `cargo kani --version` succeeds; `cargo kani --harness H` prints a pass; `cargo test` prints $SHIM_TEST_OUTPUT
cat > "$tmp/bin/cargo" << 'SH'
#!/bin/sh
case "$1" in
  kani) if [ "$2" = "--version" ]; then echo "cargo-kani 0"; else echo "VERIFICATION:- SUCCESSFUL"; fi ;;
  test) printf '%s\n' "$SHIM_TEST_OUTPUT" ;;
esac
exit 0
SH
chmod +x "$tmp/bin/cargo"
printf 'x\n' > "$tmp/empty/none.rs"
printf '#[kani::proof]\nfn one_harness() {}\n' > "$tmp/proofs/p.rs"
check() { # name, expected exit, grep pattern, rc, output
  if [ "$4" = "$2" ] && grep -q -- "$3" <<< "$5"; then echo "  ok  $1"; else echo "FAIL  $1: exit $4, output: $5" >&2; fails=1; fi
}
export PATH="$tmp/bin:$PATH"

rc=0; out="$(KANI_PROOFS_DIR="$tmp/empty" timeout 10 "$kani" 2>&1)" || rc=$?
check "kani with no harness exits 2" 2 'no harness' "$rc" "$out"

rc=0; out="$(KANI_PROOFS_DIR="$tmp/proofs" timeout 10 "$kani" 2>&1)" || rc=$?
check "kani with one harness passes" 0 'one_harness' "$rc" "$out"

# without timeout or gtimeout on PATH: warn on stderr, still run. A PATH of only the shim, bash tools linked in.
for t in bash grep sed dirname mktemp env head tail awk cat sh; do ln -sf "$(command -v "$t")" "$tmp/nolimit/$t"; done
cp "$tmp/bin/cargo" "$tmp/nolimit/cargo"
rc=0; out="$(PATH="$tmp/nolimit" KANI_PROOFS_DIR="$tmp/proofs" "$(command -v bash)" "$kani" 2>&1)" || rc=$?
check "kani without timeout warns about no limit" 0 'no time limit' "$rc" "$out"

rc=0; out="$(SHIM_TEST_OUTPUT=$'running 0 tests\n\ntest result: ok. 0 passed; 0 failed' timeout 10 "$shuttle" smoke 2>&1)" || rc=$?
check "shuttle smoke with zero tests exits 2" 2 'ran no test' "$rc" "$out"

rc=0; out="$(SHIM_TEST_OUTPUT=$'running 3 tests\n\ntest result: ok. 3 passed; 0 failed' timeout 10 "$shuttle" smoke 2>&1)" || rc=$?
check "shuttle smoke with passing tests exits 0" 0 '3 passed' "$rc" "$out"
exit "$fails"
