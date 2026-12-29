#!/usr/bin/env bash
# Tests for what linux-mutants.yml reads from proto/scripts/mutants (#2293). No cargo, no network: the module table only.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
mutants="$here/mutants"
workflow="$repo/.github/workflows/linux-mutants.yml"
fails=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }

for m in gateway-policy domain-security gateway-claims keys custody store-crypto store-claims archive; do
  if ! out="$("$mutants" --globs "$m" 2>&1)" || [ -z "$out" ]; then
    bad "--globs $m prints the module's files: $out"
    continue
  fi
  missing=""
  while IFS= read -r glob; do
    case "$glob" in '**/src/'*.rs) ;; *) missing="$missing $glob(form)" ;; esac
    compgen -G "$repo/proto/klatch/${glob#'**/'}" > /dev/null || missing="$missing $glob"
  done <<< "$out"
  if [ -z "$missing" ]; then ok "--globs $m names files that exist"; else bad "--globs $m:$missing"; fi
done
"$mutants" --globs no-such-module > /dev/null 2>&1
if [ $? -eq 2 ]; then ok "an unknown module is refused"; else bad "an unknown module must exit 2"; fi
if ! "$mutants" --globs > /dev/null 2>&1; then ok "--globs needs a module"; else bad "--globs with no module must fail"; fi

# a split file of a measured module is listed or left out by name (#3408), so code moved out of a listed file is seen
if out="$("$mutants" --unplaced 2>&1)" && [ -z "$out" ]; then ok "every split of a listed file is listed or left out by name"; else bad "split files in no module and not left out: $out"; fi
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/domain/credentials" "$tmp/gateway/gateway"
touch "$tmp/domain/credentials.rs" "$tmp/domain/credential_new.rs" "$tmp/domain/credentials/part.rs" \
  "$tmp/domain/new_scope.rs" "$tmp/domain/credentials/tests.rs" "$tmp/domain/scope_tests.rs" "$tmp/domain/unrelated.rs"
out="$("$mutants" --unplaced "$tmp" 2>&1 | sort | tr '\n' ' ')"
if [ "$out" = "src/domain/credential_new.rs src/domain/credentials/part.rs src/domain/new_scope.rs " ]; then
  ok "--unplaced names a new split and no test or unrelated file"
else bad "--unplaced on a planted tree: $out"; fi
left="$("$mutants" --left-out 2>&1)"
stale=""
while read -r f why; do
  [ -f "$repo/proto/klatch/$f" ] && [ -n "$why" ] || stale="$stale $f"
done <<< "$left"
if [ -n "$left" ] && [ -z "$stale" ]; then ok "each file left out exists and says why"; else bad "left out, missing or with no reason:$stale"; fi

# the owner's rule: these runs are started by hand, never by a push, a pull request or a schedule
triggers="$(sed -n '/^on:/,/^permissions:/p' "$workflow" | grep -E '^  [a-z_]+:' | tr -d ' :' | tr '\n' ' ')"
if [ "$triggers" = "workflow_dispatch " ]; then ok "the workflow is started by hand only"; else bad "triggers: $triggers"; fi
if grep -q 'scripts/mutants --globs' "$workflow"; then ok "the workflow takes its files from the module table"; else bad "the workflow does not read the module table"; fi

# a shard that loses its runner (#3444): each mutant is named as it starts, one shard can run alone, tests are bounded
out="$(printf '%s\n' 'Found 2 mutants to test' 'DEBUG cargo_mutants::lab: starting jobserver' \
  'DEBUG worker thread{build_dir="/x"}:mutant{name="src/a.rs:3:5: replace f with 0"}:run{phase=Test}: start process quoted_argv=cargo' \
  'TRACE worker thread{build_dir="/x"}:mutant{name="src/a.rs:3:5: replace f with 0"}: cargo_mutants::mutant: apply' \
  'error: something broke' | "$mutants" --names 2>&1)"
if [ "$out" = 'Found 2 mutants to test
mutant: Test src/a.rs:3:5: replace f with 0
error: something broke' ]; then ok "--names names each mutant as it starts and drops the other debug lines"; else bad "--names: $out"; fi
after="$(grep -A1 'scripts/mutants --names$' "$workflow")" # the filter's line and the one that reads the status
# shellcheck disable=SC2016 # the workflow's text is matched as it stands
if grep -q -- '-L debug' "$workflow" && grep -q '^ *rc=${PIPESTATUS\[0\]}$' <<< "$after"; then
  ok "the workflow names the running mutant and keeps cargo-mutants' exit status"
else bad "the workflow does not name the running mutant"; fi
if grep -q "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER: 'prlimit --data=[0-9]* --'" "$workflow"; then
  ok "each test process has a memory limit"; else bad "no memory limit on the test processes"; fi
plan() { # MODULE SHARDS ONLY: run the plan step's script, print its outputs
  : > "$tmp/out"
  MODULE="$1" SHARDS="$2" ONLY="$3" PARALLEL=2 GITHUB_OUTPUT="$tmp/out" bash -e -c \
    "$(sed -n '/- id: plan/,/^  mutants:/p' "$workflow" | sed -n '/run: |/,$p' | sed '1d;/^  mutants:/d')" 2> /dev/null || { echo refused; return; }
  grep '^shard=' "$tmp/out"
}
got="$(plan domain-security 3 '') $(plan domain-security 8 0) $(plan domain-security 8 7) $(plan domain-security 8 8) $(plan domain-security 8 '1,2')"
if [ "$got" = 'shard=[0,1,2] shard=[0] shard=[7] refused refused' ]; then ok "one shard of a module can run alone"; else bad "plan: $got"; fi

# a module with files of the binary runs the binary's unit tests too, or every mutant there is listed as missed (#3461)
got=""
for m in domain-security custody keys archive gateway-claims; do got="$got $m:$("$mutants" --targets "$m" 2>&1 | tr '\n' ' ')"; done
if [ "$got" = ' domain-security:--lib  custody:--lib  keys:--lib  archive:--lib --bin=klatch  gateway-claims:--lib --bin=klatch ' ]; then
  ok "--targets names the binary for a module with binary files"; else bad "--targets:$got"; fi
"$mutants" --targets no-such-module > /dev/null 2>&1
if [ $? -eq 2 ]; then ok "--targets refuses an unknown module"; else bad "--targets with an unknown module must exit 2"; fi
if grep -q 'scripts/mutants --targets' "$workflow" && ! grep -q -- '--cargo-test-arg=--lib' "$workflow"; then
  ok "the workflow takes its test targets from the module table"; else bad "the workflow does not read the test targets"; fi

# the memory limit of local runs (#3457). The stand-in stops by itself at 400 MB, so a broken guard never runs away.
guard="$here/mem-guard"
cat > "$tmp/eat.py" << 'EOF'
import os, sys, time
kept = []
for _ in range(int(sys.argv[2]) // 20):
    kept.append(b"x" * (20 * 1024 * 1024))
    time.sleep(0.05)
time.sleep(float(sys.argv[3]))
open(sys.argv[1], "w").write("survived")
EOF
gone() { ! pgrep -f "$tmp/eat.py" > /dev/null; }
MUTANTS_MAX_MEM_MB=100 "$guard" python3 -I "$tmp/eat.py" "$tmp/one" 400 1 > /dev/null 2> "$tmp/err"
rc=$?
if [ "$rc" -ne 0 ] && [ ! -e "$tmp/one" ] && grep -q '^mem-guard: killed' "$tmp/err" && gone; then
  ok "mem-guard kills a process over the limit and fails"; else bad "over the limit: rc $rc $(cat "$tmp/err")"; fi
# shellcheck disable=SC2016 # expanded by the inner shell, or matched as it stands
MUTANTS_MAX_MEM_MB=100 "$guard" sh -c 'python3 -I "$1" "$2" 400 1; exit 0' sh "$tmp/eat.py" "$tmp/two" > /dev/null 2> "$tmp/err"
rc=$?
if [ "$rc" -ne 0 ] && [ ! -e "$tmp/two" ] && gone; then
  ok "mem-guard kills a child over the limit and fails the run"; else bad "child over the limit: rc $rc $(cat "$tmp/err")"; fi
# shellcheck disable=SC2016 # expanded by the inner shell, or matched as it stands
MUTANTS_MAX_MEM_MB=500 "$guard" sh -c 'python3 -I "$1" "$2" 20 0; exit 7' sh "$tmp/eat.py" "$tmp/three" 2> "$tmp/err"
rc=$?
if [ "$rc" -eq 7 ] && [ -e "$tmp/three" ] && [ ! -s "$tmp/err" ]; then
  ok "mem-guard passes on the status of a run under the limit"; else bad "under the limit: rc $rc $(cat "$tmp/err")"; fi
MUTANTS_MAX_MEM_MB=500 "$guard" python3 -I "$tmp/eat.py" "$tmp/four" 20 30 > /dev/null 2>&1 &
pid=$!
for _ in $(seq 100); do gone || break; sleep 0.05; done
kill -TERM "$pid"
wait "$pid"
for _ in $(seq 100); do gone && break; sleep 0.05; done
if gone && [ ! -e "$tmp/four" ]; then ok "ending mem-guard ends what it runs"; else bad "mem-guard left its process behind"; pkill -9 -f "$tmp/eat.py"; fi
MUTANTS_MAX_MEM_MB=lots "$guard" true > /dev/null 2>&1
if [ $? -eq 2 ]; then ok "mem-guard refuses a limit that is not a number"; else bad "a bad limit must exit 2"; fi
# shellcheck disable=SC2016 # expanded by the inner shell, or matched as it stands
if grep -qF '"CARGO_TARGET_${host}_RUNNER=$tree/proto/scripts/mem-guard"' "$mutants"; then
  ok "a local run puts its test binaries under mem-guard"; else bad "a local run has no memory limit"; fi

[ "$fails" -eq 0 ] && echo "test-mutants: all passed"
exit $((fails > 0))
