#!/usr/bin/env bash
# release/nightly-gate-report.sh files or comments on ONE tracking issue when the nightly gate fails, and says so when it passes
# again (#2747). gh is a stub here: it records every call and answers the issue list from a fixture. No network.
# shellcheck disable=SC2016,SC2015
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-nightly.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  ok  $1"; }
bad() { echo "FAIL  $1" >&2; fails=1; }
mkdir -p "$work/bin"
# the stub: logs "METHOD path fields" per call; a GET of the issues list prints $FAKE_ISSUES
cat > "$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_CALLS"
case "$*" in
  *graphql*) echo "graphql is never used" >&2; exit 9 ;;
  *"repos/o/r/issues?"*)
    expr=""; prev=""
    for a in "$@"; do [ "$prev" = "--jq" ] && expr="$a"; prev="$a"; done
    jq -r "$expr" "$FAKE_ISSUES" ;;
esac
exit 0
STUB
chmod +x "$work/bin/gh"
export PATH="$work/bin:$PATH" GH_REPO=o/r RUN_URL=https://github.com/o/r/actions/runs/42 FAKE_CALLS="$work/calls" FAKE_ISSUES="$work/issues"
log="$work/gate.log"
printf '[1/20] fmt ok (1s)\n[11/20] release and shell checks FAILED\n\nFAILED at step 11: release and shell checks\n----- last lines -----\nSECRET_TOKEN=abc\n' > "$log"
run() { : > "$work/calls"; "$here/nightly-gate-report.sh" "$@" > "$work/out" 2>&1; }

echo '[]' > "$work/issues"
run fail "$log" && ok "fail with no open issue exits 0" || bad "fail with no open issue exits 0"
grep -q 'POST repos/o/r/issues' "$work/calls" && ok "creates the tracking issue" || bad "creates the tracking issue"
grep -q 'title=Nightly gate failed on main' "$work/calls" && ok "uses the fixed title" || bad "uses the fixed title"
grep -q 'release and shell checks' "$work/calls" && ok "names the failing step" || bad "names the failing step"
grep -q "$RUN_URL" "$work/calls" && ok "names the run URL" || bad "names the run URL"
grep -q 'SECRET_TOKEN' "$work/calls" && bad "log lines leak into the issue" || ok "log lines stay out of the issue"

echo '[{"number":7,"title":"Nightly gate failed on main"}]' > "$work/issues"
run fail "$log"
grep -q 'POST repos/o/r/issues/7/comments' "$work/calls" && ok "comments on the open issue" || bad "comments on the open issue"
grep -q 'POST repos/o/r/issues ' "$work/calls" && bad "opened a second issue" || ok "opens no second issue"

echo '[{"number":8,"title":"Nightly gate failed on main","pull_request":{}},{"number":9,"title":"Something else"}]' > "$work/issues"
run fail "$log"
grep -q 'POST repos/o/r/issues ' "$work/calls" && ok "ignores a pull request and other titles" || bad "ignores a pull request and other titles"

printf 'gate: died before any step\n' > "$work/nostep.log"
echo '[]' > "$work/issues"
run fail "$work/nostep.log"
grep -q 'unknown step' "$work/calls" && ok "a log with no FAILED line says the step is unknown" || bad "unknown step wording"

echo '[{"number":7,"title":"Nightly gate failed on main"}]' > "$work/issues"
run pass
grep -q 'POST repos/o/r/issues/7/comments' "$work/calls" && grep -q 'PATCH repos/o/r/issues/7' "$work/calls" && ok "pass comments and closes the open issue" || bad "pass comments and closes"
echo '[]' > "$work/issues"
run pass
grep -q 'POST\|PATCH' "$work/calls" && bad "pass with no issue wrote something" || ok "pass with no open issue writes nothing"

# the gate script tests (#2963): the second log, empty first argument when the gate itself passed
slog="$work/scripts.log"
printf '  ok    a\n  FAIL  b: SECRET_TOKEN=abc\n\n1 gate script test(s) failed\n' > "$slog"
echo '[]' > "$work/issues"
run fail "" "$slog" && ok "a failure of only the script tests exits 0" || bad "a failure of only the script tests exits 0"
grep -q 'POST repos/o/r/issues ' "$work/calls" && grep -q 'proto/scripts/test-scripts.sh (1 failed)' "$work/calls" && ok "names the script tests and the count" || bad "names the script tests and the count"
grep -q 'SECRET_TOKEN' "$work/calls" && bad "script log lines leak into the issue" || ok "script log lines stay out of the issue"
grep -q 'failed on main at' "$work/calls" && bad "claims the gate failed at a step" || ok "claims no gate step when the gate passed"
echo '[{"number":7,"title":"Nightly gate failed on main"}]' > "$work/issues"
run fail "$log" "$slog"
[ "$(grep -c 'POST' "$work/calls")" = 1 ] && grep -q 'step 11' "$work/calls" && grep -q 'test-scripts.sh (1 failed)' "$work/calls" && ok "both failures go in one comment" || bad "both failures go in one comment"
printf 'killed\n' > "$work/cut.log"
run fail "" "$work/cut.log"
grep -q 'test-scripts.sh (no summary line' "$work/calls" && ok "a script log with no summary still names the script" || bad "script log with no summary"
workflow="$here/../.github/workflows/nightly-gate.yml"
grep -q 'proto/scripts/test-scripts.sh 2>&1 | tee' "$workflow" && ok "the nightly workflow runs test-scripts.sh" || bad "the nightly workflow does not run test-scripts.sh"
grep -q "steps.scripts.outcome == 'failure'" "$workflow" && ok "the nightly workflow reports a script test failure" || bad "a script test failure is not reported"

run bogus && bad "unknown mode accepted" || ok "unknown mode refused"
grep -rq graphql "$here/nightly-gate-report.sh" && bad "the script names graphql" || ok "REST only"
grep -qF $'\xe2\x80\x94' "$here/nightly-gate-report.sh" "$here/../.github/workflows/nightly-gate.yml" 2>/dev/null && bad "em dash" || ok "no em dash"
exit "$fails"
