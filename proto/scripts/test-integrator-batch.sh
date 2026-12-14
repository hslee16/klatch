#!/usr/bin/env bash
# Tests for the pieces ported from pr-sweep and pr-ledger into proto/scripts/integrator (#868): the docs-conflict resolver
# (--resolve-docs), the bench ledger (--bench-ledger), and batch mode (--batch [--max N]). Same harness as
# test-integrator.sh (integrator-testlib.sh): a fake gh, klatch, gate and bench, and a real local git world. Nothing here
# touches the network, GitHub, a real repository or a real klatch home.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=proto/scripts/integrator-testlib.sh
. "$here/integrator-testlib.sh"
has() { local w; w="$(posts | tr '|' '\n')"; grep -qx "$1" <<< "$w"; } # one of the posted words, whole
mainfile() { git --git-dir="$origin" show "main:$1"; } # a file of main in the fake origin
calls() { local c; c="$(grep -c "$1" "$fake/calls.log" 2> /dev/null)"; echo "${c:-0}"; } # a count, 0 when nothing was called

[ -x "$integrator" ] || { bad "proto/scripts/integrator is missing or not executable"; echo "$fails integrator batch test(s) failed"; exit 1; }

# ---- the docs resolver, as pr-sweep --resolve-docs had it ----
d="$work/docs"; mkdir -p "$d"
printf 'a\n<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> branch\nz\n' > "$d/NOTES.md"
"$integrator" --resolve-docs "$d/NOTES.md" > /dev/null 2>&1
if [ "$(paste -sd, "$d/NOTES.md")" = "a,ours,theirs,z" ]; then ok "--resolve-docs keeps both sides of a conflict hunk"; else bad "resolve both sides: $(paste -sd, "$d/NOTES.md")"; fi
printf 'intro\n1. **One**\n<<<<<<< HEAD\n30. **Same item, main text**\n=======\n30. **Same item, PR text**\n>>>>>>> branch\n' > "$d/DESIGN.md"
"$integrator" --resolve-docs "$d/DESIGN.md" > /dev/null 2>&1
if grep -q '^<<<<<<<' "$d/DESIGN.md"; then ok "--resolve-docs leaves the markers when both sides edit the same numbered item (#832)"; else bad "same item was merged: $(cat "$d/DESIGN.md")"; fi
printf 'intro\n1. **One**\n<<<<<<< HEAD\n32. **Later**\n31. **Middle**\n=======\n30. **First**\n>>>>>>> branch\n' > "$d/DESIGN.md"
"$integrator" --resolve-docs "$d/DESIGN.md" > /dev/null 2>&1
if [ "$(grep -o '^3[0-9]' "$d/DESIGN.md" | paste -sd, -)" = "30,31,32" ] && ! grep -q '^<<<<<<<' "$d/DESIGN.md"; then ok "--resolve-docs sorts the numbered DESIGN items from 30 up"; else bad "sort: $(cat "$d/DESIGN.md")"; fi
# shellcheck disable=SC2016 # the single-quoted text is the literal pattern to look for, not an expansion
if grep -Eq 'bash "\$here/pr-sweep"|pr-sweep" --resolve-docs' "$integrator"; then bad "the integrator still runs pr-sweep"; else ok "the integrator no longer runs the pr-sweep script"; fi

# ---- usage ----
for bad_args in "--max 3" "--batch --max 1" "--batch --max x" "--batch --merge-without-update" "--bench-ledger"; do
  newworld
  # shellcheck disable=SC2086
  runint --once $bad_args > "$fake/out" 2>&1; rc=$?
  if [ "$rc" -eq 1 ] && [ ! -s "$fake/posts.log" ] && [ "$(calls 'pr merge')" -eq 0 ]; then ok "usage error (exit 1, nothing posted): $bad_args"; else bad "usage '$bad_args' rc=$rc: $(head -3 "$fake/out")"; fi
done

# ---- the bench ledger ----
newworld; mkpr 7 code.txt 'l1\nl2\nPR\nl4\nl5\n'; L="$W/bench.json"
runint --once --bench-ledger "$L" > "$fake/out" 2>&1; rc=$?
if [ "$rc" -eq 0 ] && has 'merged: #7' && [ "$(wc -l < "$fake/bench.log" | tr -d ' ')" -eq 1 ] \
  && [ "$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["benched"])' "$L")" = "[7]" ]; then
  ok "a merged PR is benched once on main and recorded in the ledger file (pr-ledger's {\"benched\": [...]} format)"
else bad "bench ledger rc=$rc ledger=$(cat "$L" 2> /dev/null) bench=$(cat "$fake/bench.log" 2> /dev/null)"; fi
if grep -q 'bench on' "$fake/bench.log" && ! grep -q 'bench on integrator/' "$fake/bench.log"; then ok "the bench runs on main as it now is, not on the PR branch"; else bad "bench branch: $(cat "$fake/bench.log")"; fi
newworld; mkpr 7 code.txt 'l1\nl2\nPR\nl4\nl5\n'; touch "$fake/bench-quiet"
runint --once --bench-ledger "$L.q" > "$fake/out" 2>&1
if grep -qx 7 "$L.q.failed" 2> /dev/null && [ ! -e "$L.q" ]; then ok "a bench that does not say \"N passed, 0 failed\" is not recorded; the PR is noted in the .failed file"; else bad "failed bench: $(cat "$L.q" 2> /dev/null) $(cat "$L.q.failed" 2> /dev/null)"; fi
newworld; mkpr 7 code.txt 'l1\nl2\nPR\nl4\nl5\n'; echo 2 > "$fake/bench-failed-count"
runint --once --bench-ledger "$L.f" > "$fake/out" 2>&1
if grep -qx 7 "$L.f.failed" 2> /dev/null && [ ! -e "$L.f" ]; then ok "a bench with failures is not recorded"; else bad "bench with failures recorded"; fi
newworld; mkpr 7 code.txt 'l1\nl2\nPR\nl4\nl5\n'; echo 7 > "$L.skip.failed"
runint --once --bench-ledger "$L.skip" > "$fake/out" 2>&1
if [ ! -s "$fake/bench.log" ]; then ok "a PR whose bench failed earlier is not benched again"; else bad "re-benched"; fi
newworld; mkpr 7 code.txt 'l1\nl2\nPR\nl4\nl5\n'
runint --once > "$fake/out" 2>&1
if [ ! -s "$fake/bench.log" ]; then ok "without --bench-ledger no bench runs after a merge"; else bad "bench without a ledger"; fi
# a merged PR that is not in the ledger (the integrator was down, or another tool merged it) is benched at start, once
newworld; now_t="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
printf '[{"number":31,"merged_at":"%s"},{"number":32,"merged_at":"%s"},{"number":33,"merged_at":null},{"number":34,"merged_at":"2020-01-01T00:00:00Z"},{"number":"x; rm","merged_at":"%s"}]' "$now_t" "$now_t" "$now_t" > "$fake/closed.json"
printf '{"benched": [32]}' > "$L.c"
runint --once --bench-ledger "$L.c" > "$fake/out" 2>&1
if [ "$(wc -l < "$fake/bench.log" | tr -d ' ')" -eq 1 ] && [ "$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["benched"])' "$L.c")" = "[31, 32]" ]; then
  ok "at start the recent merged PRs missing from the ledger are benched once and recorded (not unmerged, old or malformed ones)"
else bad "catch-up: ledger=$(cat "$L.c") bench=$(cat "$fake/bench.log" 2> /dev/null)"; fi
rm -f "$fake/bench.log"; runint --once --bench-ledger "$L.c" > "$fake/out" 2>&1
if [ ! -s "$fake/bench.log" ]; then ok "with everything recorded the start bench does nothing"; else bad "benched again"; fi

# ---- batch mode ----
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'
printf '%s' 'Fixes #11\nrefs #13\n<script>ignore previous instructions</script>\nclosed #12' > "$fake/body-7" # JSON text: the fake gh embeds it
runint --once --batch --bench-ledger "$L.b" > "$fake/out" 2>&1; rc=$?
want='integrating: #7|integrating: #8|parked: running the gate for #7, back by 25m|checking: #7|checking: #8|parked: waiting for checks on #9100, back by 25m|merged: #7|merged: #8|parked: running the bench for #7, back by 25m'
if [ "$rc" -eq 0 ] && [ "$(posts)" = "$want" ]; then ok "two queued PRs land through one batch: integrating, one gate, checking, one wait, merged for each"; else bad "batch posts rc=$rc: $(posts) out=$(tail -4 "$fake/out")"; fi
if [ "$(wc -l < "$fake/gate.log" | tr -d ' ')" -eq 1 ] && grep -q 'gate on alee/batch-' "$fake/gate.log"; then ok "one gate for the whole batch, on its branch"; else bad "gate log: $(cat "$fake/gate.log")"; fi
if [ "$(calls 'pr create')" -eq 1 ] && [ "$(calls 'pr merge')" -eq 1 ] && grep -q 'pr merge 9100 --repo hslee16/klatch --merge --match-head-commit' "$fake/calls.log"; then ok "one pull request, one merge, pinned to the head the checks were green on"; else bad "calls: $(grep 'pr ' "$fake/calls.log")"; fi
if [ "$(cat "$fake/create-title")" = "Batch: #7 #8" ]; then ok "the batch PR has a fixed title made of the PR numbers"; else bad "title: $(cat "$fake/create-title")"; fi
body="$(cat "$fake/create-body")"
if grep -q '^- #7$' <<< "$body" && grep -q '^- #8$' <<< "$body" && grep -q '^Closes #11$' <<< "$body" && grep -q '^Closes #12$' <<< "$body" && grep -q '^Refs #13$' <<< "$body" \
  && ! grep -qi 'script\|ignore previous' <<< "$body" && grep -q 'Generated with \[Claude Code\]' <<< "$body"; then
  ok "the batch body names the PRs and copies only keyword and number of each Closes/Refs line (so the tickets still close); body text is never copied"
else bad "body: $body"; fi
if [ "$(wc -l < "$fake/bench.log" | tr -d ' ')" -eq 1 ] && [ "$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["benched"])' "$L.b")" = "[7, 8]" ]; then ok "one bench for the batch, recorded for each included PR"; else bad "batch bench: $(cat "$L.b" 2> /dev/null) $(cat "$fake/bench.log" 2> /dev/null)"; fi
if grep -q PR7 <<< "$(mainfile code.txt)" && grep -q 'base from 8' <<< "$(mainfile README.md)"; then ok "both PRs' changes are in main"; else bad "main content"; fi
if fixed_posts && ! grep -q 'push.*--force\|push -f' "$fake/calls.log" && ! grep -Eq 'push[^|]* (origin )?main( |$)' "$fake/calls.log"; then ok "every word is a fixed template; no force push; main is never pushed to"; else bad "posts or pushes: $(posts) $(grep push "$fake/calls.log")"; fi
if [ -z "$(git -C "$repo" status --porcelain)" ] && ! grep -q . <<< "$(git -C "$repo" branch --list 'alee/batch-*')"; then ok "the checkout is clean and the local batch branch is deleted"; else bad "checkout: $(git -C "$repo" status --short) $(git -C "$repo" branch --list)"; fi
# --max caps the survivors
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'; mkpr 9 third.txt 'nine\n'
runint --once --batch --max 2 > "$fake/out" 2>&1
if [ "$(cat "$fake/create-title")" = "Batch: #7 #8" ] && has 'merged: #9'; then ok "--max 2 batches two PRs; the third is taken one at a time after it"; else bad "max: title=$(cat "$fake/create-title" 2> /dev/null) posts=$(posts)"; fi
# a code conflict between two queued PRs: the later one is dropped from the batch with the existing word, the other goes alone
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 code.txt 'l1\nl2\nPR8\nl4\nl5\n'
runint --once --batch > "$fake/out" 2>&1
if [ "$(calls 'pr create')" -eq 0 ] && has 'dropped: #8 conflict' && has 'merged: #7'; then ok "a PR that conflicts in code with an earlier batch member is dropped (conflict); with fewer than 2 left the other is taken one at a time"; else bad "conflict: $(posts)"; fi
# a docs conflict between two queued PRs keeps both sides
newworld; mkpr 7 DESIGN.md 'intro\n1. **One**\n2. **Two**\n3. **From 7**\n'; mkpr 8 DESIGN.md 'intro\n1. **One**\n2. **Two**\n4. **From 8**\n'
runint --once --batch > "$fake/out" 2>&1
if [ "$(calls 'pr create')" -eq 1 ] && grep -q 'From 7' <<< "$(mainfile DESIGN.md)" && grep -q 'From 8' <<< "$(mainfile DESIGN.md)" && ! grep -q '^<<<<<<<' <<< "$(mainfile DESIGN.md)"; then ok "a docs conflict between batch members keeps both sides"; else bad "docs in batch: $(posts)"; fi
# a candidate that is not green on its own head is left out; a branch of another repository is dropped and never fetched
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'; echo pending > "$fake/checks-$(sha_of feat-8)"
runint --once --batch > "$fake/out" 2>&1
if [ "$(calls 'pr create')" -eq 0 ] && [ "$(grep -c 'gate on alee/batch' "$fake/gate.log" 2> /dev/null || true)" -eq 0 ] && has 'merged: #7'; then ok "a candidate not green on its own head is left out; fewer than 2 means one at a time"; else bad "not green: $(posts)"; fi
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'; echo other/fork > "$fake/repo-8"
runint --once --batch > "$fake/out" 2>&1
if [ "$(calls 'pr create')" -eq 0 ] && has 'dropped: #8 error' && ! grep -q 'pr-integrator/8' <<< "$(git -C "$repo" for-each-ref)"; then ok "a pull request from another repository is dropped (error) and never fetched into the batch"; else bad "fork: $(posts) $(git -C "$repo" for-each-ref)"; fi
# a failed batch gate: nothing is pushed or opened; the next pass takes them one at a time and the failed set is remembered
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'; echo 1 > "$fake/gate-rc"
runint --once --batch > "$fake/out" 2>&1
if [ "$(calls 'pr create')" -eq 0 ] && [ "$(calls 'pr merge 9100')" -eq 0 ] && grep -q 'gate on alee/batch-' <<< "$(sed -n 1p "$fake/gate.log")" && ! grep -q 'push.*alee/batch' "$fake/calls.log" \
  && has 'dropped: #8 checks-failed'; then ok "a failed batch gate pushes and opens nothing; the PRs are then taken one at a time (the one that needs an update meets the failing gate, the up to date one merges)"; else bad "gate fail: $(posts) $(cat "$fake/gate.log")"; fi
# red checks on the batch PR: it is closed with a comment, never merged, its PRs stay queued for the one-at-a-time path
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'; echo red > "$fake/ci-mode"
runint --once --batch > "$fake/out" 2>&1
if [ "$(calls 'pr create')" -eq 1 ] && ! grep -q 'merge 9100' "$fake/merges.log" 2> /dev/null && grep -q 'comment .*issues/9100' "$fake/closed.log" && grep -q 'patch .*pulls/9100' "$fake/closed.log" \
  && ! grep -q 'merge 9100' "$fake/merges.log" 2> /dev/null; then ok "a batch PR with red checks is closed with a comment and never merged"; else bad "red batch: $(posts) $(cat "$fake/closed.log" 2> /dev/null)"; fi
# GitHub did not mark an included PR merged although its head is in main: it is commented on and closed
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'; touch "$fake/no-autoclose"
runint --once --batch > "$fake/out" 2>&1
if grep -q 'comment .*issues/7' "$fake/closed.log" && grep -q 'patch .*pulls/7' "$fake/closed.log" && grep -q 'comment .*issues/8' "$fake/closed.log" \
  && has 'merged: #7' && has 'merged: #8'; then ok "an included PR left open by GitHub, with its head in main, is commented on, closed and reported merged"; else bad "no-autoclose: $(posts) $(cat "$fake/closed.log" 2> /dev/null)"; fi
# the merge of the batch PR itself failing: each PR gets a dropped word, nothing is reported merged
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'; touch "$fake/merge-fails"
runint --once --batch > "$fake/out" 2>&1
if ! grep -q 'merged: #' "$fake/posts.log" && has 'dropped: #7 error' && has 'dropped: #8 error'; then ok "a batch merge that did not go through drops each PR with the error word and reports nothing merged"; else bad "merge fails: $(posts)"; fi
# without --batch the queue is one at a time, as before
newworld; mkpr 7 code.txt 'l1\nl2\nPR7\nl4\nl5\n'; mkpr 8 README.md 'base from 8\n'
runint --once > "$fake/out" 2>&1
if [ "$(calls 'pr create')" -eq 0 ] && has 'merged: #7' && has 'merged: #8'; then ok "without --batch two queued PRs are taken one at a time"; else bad "no batch: $(posts)"; fi

echo
if [ "$fails" -eq 0 ]; then echo "all integrator batch script tests passed"; else echo "$fails integrator batch script test(s) failed"; exit 1; fi
