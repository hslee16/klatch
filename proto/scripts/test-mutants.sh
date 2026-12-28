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

[ "$fails" -eq 0 ] && echo "test-mutants: all passed"
exit $((fails > 0))
