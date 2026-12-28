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

[ "$fails" -eq 0 ] && echo "test-mutants: all passed"
exit $((fails > 0))
