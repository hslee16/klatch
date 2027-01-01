#!/usr/bin/env bash
# Tests for proto/scripts/weekly-mutants and weekly-mutants.yml (#3471): a throwaway repository and a fake gh, no cargo,
# no network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
workflow="$repo/.github/workflows/weekly-mutants.yml"
fails=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

mkdir -p "$tmp/bin"
cat > "$tmp/bin/gh" << 'EOF'
#!/usr/bin/env bash
# records each call; a listing prints $GH_ISSUES (one JSON issue a line)
printf '%s\0' "$@" >> "$GH_CALLS"
printf '\n' >> "$GH_CALLS"
[ -z "${GH_FAIL:-}" ] || exit 1
case "$*" in *'-X '*) echo 7 ;; *) cat "$GH_ISSUES" 2> /dev/null || true ;; esac
EOF
chmod +x "$tmp/bin/gh"

g="$tmp/repo"
gq() { git -C "$g" -c user.name=t -c user.email=t@t -c commit.gpgsign=false "$@" > /dev/null 2>&1; }
mkdir -p "$g/proto/klatch/src/keys" "$g/proto/scripts" "$g/docs"
cp "$here/mutants" "$here/weekly-mutants" "$g/proto/scripts/" 2> /dev/null
git -C "$tmp" init -q -b main repo
commit() { # DAYS_AGO FILE TEXT
  mkdir -p "$g/$(dirname "$2")"
  echo "$3" >> "$g/$2"
  gq add -A
  GIT_COMMITTER_DATE="$(($(date +%s) - $1 * 86400)) +0000" gq commit -m "$3"
  git -C "$g" rev-parse HEAD
}
old="$(commit 30 proto/klatch/src/keys/mod.rs one)"
week="$(commit 9 docs/a.md two)"
code="$(commit 3 proto/klatch/src/keys/mod.rs three)"
docs="$(commit 1 docs/a.md four)"

issue() { # AUTHOR SHA [STATE]
  printf '{"number":7,"title":"Weekly mutation run","state":"%s","login":"%s","body":"text\\n<!-- covered: %s -->"}\n' "${3:-open}" "$1" "$2"
}
run() { # args for the script; env SINCE, RESULT, ...
  : > "$tmp/calls"
  : > "$tmp/out"
  (cd "$g" && PATH="$tmp/bin:$PATH" GH_CALLS="$tmp/calls" GH_ISSUES="$tmp/issues" GH_REPO=o/r GITHUB_OUTPUT="$tmp/out" \
    RUN_URL=https://example.invalid/run "$g/proto/scripts/weekly-mutants" "$@" > "$tmp/log" 2>&1)
}
out() { sed -n "s/^$1=//p" "$tmp/out"; }
wrote() { grep -q -- "$1" <<< "$(tr '\0' ' ' < "$tmp/calls")"; }
got() { echo "$(cat "$tmp/log") // $(cat "$tmp/out")"; }

issue 'github-actions[bot]' "$old" > "$tmp/issues"
SINCE='' run range
if [ "$(out base)" = "$old" ] && [ "$(out head)" = "$docs" ] && [ "$(out run)" = true ] && [ "$(out move)" = true ] && [ "$(out shards)" = 8 ]; then
  ok "the range starts where the ticket says the last complete run ended"; else bad "range from the ticket: $(got)"; fi
issue 'github-actions[bot]' "$code" > "$tmp/issues"
SINCE='' run range
if [ "$(out run)" = false ] && [ "$(out base)" = "$code" ]; then ok "no security source changed: nothing runs"; else bad "docs only: $(got)"; fi
issue 'someone-else' "$docs" > "$tmp/issues"
SINCE='' run range
if [ "$(out base)" = "$week" ]; then ok "with no ticket of the workflow's own, the range starts a week back"; else bad "first run or a forged ticket: $(got)"; fi
SINCE="$old" run range
if [ "$(out base)" = "$old" ] && [ "$(out move)" = false ]; then ok "a range given by hand does not move the covered mark"; else bad "since by hand: $(got)"; fi
if ! SINCE='--output=x' run range; then ok "a since that is an option is refused"; else bad "option since: $(got)"; fi
issue 'github-actions[bot]' 0123456789012345678901234567890123456789 > "$tmp/issues"
if ! SINCE='' run range; then ok "a covered commit that is not on this branch fails the run"; else bad "unknown mark: $(got)"; fi
if ! SINCE='' GH_FAIL=1 run range; then ok "an unreadable ticket list fails the run, it does not guess a week"; else bad "gh failed: $(got)"; fi
for i in $(seq 1 6500); do echo "l$i"; done > "$tmp/big"
big="$(commit 0 proto/klatch/src/keys/mod.rs "$(cat "$tmp/big")")"
issue 'github-actions[bot]' "$old" > "$tmp/issues"
SINCE='' run range
if [ "$(out shards)" = 20 ]; then ok "a large range is split into the most shards"; else bad "large range: $(got)"; fi

res="$tmp/res"
mkdir -p "$res/linux-mutants-out-0" "$res/linux-mutants-out-1"
printf 'a\nb\n' > "$res/linux-mutants-out-0/caught.txt"
printf 'klatch/src/keys/mod.rs:1:1: replace x with y\n' > "$res/linux-mutants-out-1/missed.txt"
report() { # RESULT MOVE RUN DIR
  RESULT="$1" MOVE="$2" RAN="$3" BASE="$old" HEAD_SHA="$big" run report "$4"
}
issue 'github-actions[bot]' "$old" closed > "$tmp/issues"
report success true true "$res"
if wrote "issues/7/comments" && wrote 'caught 2, missed 1' && wrote 'replace x with y' && wrote "covered: $big" && wrote 'state=open'; then
  ok "a run with survivors comments, moves the mark and reopens the ticket"; else bad "report: $(tr '\0' ' ' < "$tmp/calls") // $(cat "$tmp/log")"; fi
report failure true true "$res"
if wrote 'did not complete' && ! wrote "covered: $big"; then ok "a failed run is reported and the mark stays"; else bad "failed run: $(tr '\0' ' ' < "$tmp/calls")"; fi
report cancelled true true "$tmp/none"
if wrote 'did not complete' && ! wrote "covered: $big"; then ok "a cancelled run keeps the mark"; else bad "cancelled: $(tr '\0' ' ' < "$tmp/calls")"; fi
report skipped true false "$tmp/none"
if wrote "covered: $big" && ! wrote comments; then ok "a week with no change moves the mark without a comment"; else bad "quiet week: $(tr '\0' ' ' < "$tmp/calls")"; fi
report success false true "$res"
if wrote comments && ! wrote "covered:"; then ok "a run by hand over its own range leaves the mark"; else bad "hand run: $(tr '\0' ' ' < "$tmp/calls")"; fi
printf 'klatch/src/keys/mod.rs:9:9: replace z with w\n' > "$res/linux-mutants-out-1/unchecked.txt"
report success true true "$res"
if wrote 'unchecked 1' && wrote 'replace z with w' && wrote 'Not checked against every test' && ! wrote "covered: $big"; then
  ok "a survivor the last stage could not check is listed and holds the mark"; else bad "unchecked: $(tr '\0' ' ' < "$tmp/calls")"; fi
rm "$res/linux-mutants-out-1/unchecked.txt"
printf 'klatch/src/keys/mod.rs:8:8: replace t with u\n' > "$res/linux-mutants-out-1/timeout.txt"
report success true true "$res"
if wrote 'Timed out' && wrote 'replace t with u' && wrote "covered: $big" && wrote 'state=open'; then
  ok "a timeout is listed, reopens the ticket and does not hold the mark"; else bad "timeout: $(tr '\0' ' ' < "$tmp/calls")"; fi
rm "$res/linux-mutants-out-1/timeout.txt"
if grep -q 'every_test: true' "$workflow"; then ok "the weekly run reruns survivors against every test"; else bad "no every_test in the weekly run"; fi
: > "$tmp/issues"
report failure true true "$tmp/none"
if wrote 'title=Weekly mutation run' && wrote "covered: $old"; then ok "a first run that fails opens the ticket with the old start, so nothing is lost"; else bad "first failure: $(tr '\0' ' ' < "$tmp/calls")"; fi
BASE='' HEAD_SHA='' RESULT=skipped MOVE='' RAN='' run report "$tmp/none"
if ! wrote 'covered:' ; then ok "a range step that failed writes no mark"; else bad "no range: $(tr '\0' ' ' < "$tmp/calls")"; fi

triggers="$(sed -n '/^on:/,/^permissions:/p' "$workflow" 2> /dev/null | grep -E '^  [a-z_]+:' | tr -d ' :' | tr '\n' ' ')"
if [ "$triggers" = "schedule workflow_dispatch " ]; then ok "the weekly run is scheduled or started by hand, never by a push or pull request"; else bad "triggers: $triggers"; fi
if grep -q 'uses: ./.github/workflows/linux-mutants.yml' "$workflow" && grep -q 'module: security' "$workflow" \
  && grep -q 'weekly-mutants range' "$workflow" && grep -q 'weekly-mutants report' "$workflow"; then
  ok "it runs the changed-code mode of linux-mutants.yml"; else bad "the weekly workflow does not use linux-mutants.yml"; fi
if grep -q "github.event_name != 'schedule' || github.repository == 'hslee16/klatch'" "$workflow" \
  && [ "$(grep -c 'issues: write' "$workflow")" -eq 1 ] && ! grep -qE '(contents|actions|pull-requests): write' "$workflow"; then
  ok "forks do not run it on a schedule, and only the report may write issues"; else bad "guard or permissions"; fi

union="$("$here/mutants" --globs security 2> /dev/null | sort)"
each="$(for m in gateway-policy domain-security gateway-claims keys custody store-crypto store-claims archive; do "$here/mutants" --globs "$m"; done | sort -u)"
if [ -n "$union" ] && [ "$union" = "$each" ] && grep -q -- '--bin=klatch' <<< "$("$here/mutants" --targets security)" \
  && [ -n "$("$here/mutants" --filters security)" ]; then
  ok "the module security is every module of the table"; else bad "--globs security: $union"; fi

exit $((fails > 0))
