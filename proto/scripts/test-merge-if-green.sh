#!/usr/bin/env bash
# Tests for proto/scripts/merge-if-green (#3374). gh is a stub on PATH; nothing here touches the network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
merge="$here/merge-if-green"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-merge-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }

mkdir "$work/bin"
cat > "$work/bin/gh" <<'STUB'
#!/usr/bin/env bash
# the files of $FAKE say what GitHub answers: pull (state head), one file per check name, merge-rc
echo "$*" >> "$FAKE/calls.log"
case "$*" in
  *"-X PUT repos/o/r/pulls/7/merge"*) exit "$(< "$FAKE/merge-rc")" ;;
  *check-runs*)
    for a in "$@"; do case "$a" in check_name=*) name="${a#check_name=}" ;; esac; done
    [ -f "$FAKE/$name.fail" ] && exit 1
    runs=""
    if [ -f "$FAKE/$name" ]; then
      while read -r status conclusion; do
        runs="$runs${runs:+,}{\"status\":\"$status\",\"conclusion\":\"$conclusion\"}"
      done < "$FAKE/$name"
    fi
    echo "{\"check_runs\":[$runs]}" ;;
  "api repos/o/r/pulls/7")
    read -r state head < "$FAKE/pull"
    echo "{\"state\":\"$state\",\"head\":{\"sha\":\"$head\"}}" ;;
  *) exit 9 ;;
esac
STUB
chmod +x "$work/bin/gh"

names=("test (ubuntu-latest)" "repo-checks (ubuntu-latest)" "test-clients (ubuntu-latest)")
green() { # a fresh fake with an open PR and all three checks passed
  local n
  rm -rf "$work/fake"; mkdir "$work/fake"
  echo "open abc123" > "$work/fake/pull"
  echo 0 > "$work/fake/merge-rc"
  for n in "${names[@]}"; do echo "completed success" > "$work/fake/$n"; done
  : > "$work/fake/calls.log"
}
run() { FAKE="$work/fake" PATH="$work/bin:$PATH" "$merge" "$@" > "$work/out" 2>&1; rc=$?; }
merges() { grep -c -- "-X PUT" "$work/fake/calls.log"; }
# expect <rc> <merge calls> <text the output holds> <what>
expect() {
  if [ "$rc" -eq "$1" ] && [ "$(merges)" -eq "$2" ] && grep -qF -- "$3" "$work/out"; then ok "$4"
  else bad "$4: rc=$rc merges=$(merges) out=$(< "$work/out")"; fi
}

green; run --repo o/r 7
expect 0 1 "merged #7" "all three checks passed: merges"
if grep -qF -- "-f sha=abc123 -f merge_method=merge" "$work/fake/calls.log"; then ok "the merge is pinned to the head the checks were read on"
else bad "not pinned: $(< "$work/fake/calls.log")"; fi
if [ "$(grep -c "commits/abc123/check-runs" "$work/fake/calls.log")" -eq 3 ]; then ok "the checks are read on that head"
else bad "checks read elsewhere: $(< "$work/fake/calls.log")"; fi

for n in "${names[@]}"; do
  green; echo "in_progress null" > "$work/fake/$n"; run --repo o/r 7
  expect 1 0 "$n: in_progress" "pending $n: no merge"
  green; echo "completed failure" > "$work/fake/$n"; run --repo o/r 7
  expect 1 0 "$n: failure" "failed $n: no merge"
  green; rm "$work/fake/$n"; run --repo o/r 7
  expect 1 0 "$n: missing" "missing $n: no merge"
done

green; echo "completed skipped" > "$work/fake/${names[0]}"; run --repo o/r 7
expect 1 0 "skipped" "a skipped required check: no merge"
green; printf 'completed success\ncompleted failure\n' > "$work/fake/${names[1]}"; run --repo o/r 7
expect 1 0 "failure" "one failed run among two of the same name: no merge"
green; : > "$work/fake/${names[2]}.fail"; run --repo o/r 7
expect 2 0 "could not read" "the checks cannot be read: no merge"
green; echo "closed abc123" > "$work/fake/pull"; run --repo o/r 7
expect 1 0 "closed" "a closed pull request: no merge"
green; echo 1 > "$work/fake/merge-rc"; run --repo o/r 7
expect 1 1 "not merged" "GitHub refuses the merge (a new push, a conflict): reported"
green; run --repo o/r
expect 2 0 "usage" "no pull request number: usage"
green; run --repo o/r seven
expect 2 0 "usage" "a pull request that is not a number: usage"

[ "$fails" -eq 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
