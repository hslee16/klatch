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
if [ "$triggers" = "workflow_dispatch workflow_call " ]; then ok "the workflow is started by hand or by another workflow"; else bad "triggers: $triggers"; fi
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

# two stages (#3464): the module's own tests first, then only the survivors against every test
got="$("$mutants" --filters custody 2>&1 | tr '\n' ' ') / $("$mutants" --filters keys 2>&1 | tr '\n' ' ')"
if [ "$got" = 'custody identity settle label_recovery label_rotation  / keys ' ]; then ok "--filters names the module's tests"; else bad "--filters: $got"; fi
two="$here/mutants-two-stage"
# stands in for cargo mutants: it rotates mutants.out as cargo mutants does and records its arguments
cat > "$tmp/fake-mutants" << 'EOF'
#!/usr/bin/env python3
import json, os, sys
out = os.environ["FAKE_OUT"]
with open(os.path.join(out, "calls"), "a") as f:
    f.write(json.dumps(sys.argv[1:]) + "\n")
stage = sum(1 for _ in open(os.path.join(out, "calls")))
a = sys.argv[1:]
d = os.path.join(a[a.index("-o") + 1] if "-o" in a else out, "mutants.out")
if os.path.isdir(d):
    os.rename(d, d + ".old")
os.makedirs(d)
plan = json.load(open(os.environ["FAKE_PLAN"]))[stage - 1]
kinds = {"caught": "CaughtMutant", "missed": "MissedMutant", "unviable": "Unviable", "timeout": "Timeout"}
outcomes = [{"scenario": "Baseline", "summary": "Success"}]
for kind, summary in kinds.items():
    names = plan.get(kind, [])
    open(os.path.join(d, kind + ".txt"), "w").write("".join(n + "\n" for n in names))
    outcomes += [{"scenario": {"Mutant": {"name": n}}, "summary": summary} for n in names]
json.dump({"outcomes": outcomes}, open(os.path.join(d, "outcomes.json"), "w"))
sys.exit(plan["rc"])
EOF
chmod +x "$tmp/fake-mutants"
two_run() { # plan-json: one run in an empty out directory; sets rc
  rm -rf "$tmp/two-out" && mkdir -p "$tmp/two-out"
  printf '%s' "$1" > "$tmp/plan"
  FAKE_OUT="$tmp/two-out" FAKE_PLAN="$tmp/plan" "$two" custody,identity "$tmp/two-out" -- "$tmp/fake-mutants" \
    --in-place --in-diff d.diff --shard 1/4 --sharding slice -F old -E never -o "$tmp/two-out" > "$tmp/two-log" 2>&1
  rc=$?
}
lines() { sort "$tmp/two-out/mutants.out/$1.txt" 2> /dev/null | tr '\n' ' '; }
two_run '[{"rc":3,"caught":["a"],"unviable":["u"],"missed":["x.rs:1:2: replace f(a) -> [u8] with *"],"timeout":["t|1"]},
  {"rc":2,"caught":["t|1"],"missed":["x.rs:1:2: replace f(a) -> [u8] with *"]}]'
got="$rc/$(lines caught)/$(lines missed)/$(lines unviable)/$(lines timeout)"
if [ "$got" = '2/a t|1 /x.rs:1:2: replace f(a) -> [u8] with * /u /' ]; then
  ok "the two stages add up to one result"; else bad "merged result: $got $(cat "$tmp/two-log")"; fi
got="$(python3 -I - "$tmp/two-out/calls" << 'EOF'
import json, sys
first, second = [json.loads(line) for line in open(sys.argv[1])]
common = ["--in-place", "--in-diff", "d.diff", "-E", "never"]
skip = ["--skip", "echo_guard::"]
ok1 = first[-6:] == ["--", "--", "custody", "identity"] + skip and "--shard" in first
want = {r"^x\.rs:1:2: replace f\(a\) -> \[u8\] with \*$", r"^t\|1$"}
got = {second[i + 1] for i, a in enumerate(second) if a == "-F"}
# the tests that read the source are skipped in both stages: a mutant changes the source they read (#3471)
ok2 = got == want and not {"--shard", "--sharding", "slice", "custody", "old"} & set(second) and set(common) <= set(second)
ok2 = ok2 and second[-4:] == ["--", "--"] + skip and second.count("--") == 2
print(ok1, ok2)
EOF
)"
if [ "$got" = 'True True' ]; then
  ok "stage two names every survivor exactly, unsharded, with every test"; else bad "stage arguments: $got $(cat "$tmp/two-out/calls")"; fi
"$two" --merge "$tmp/two-out" && got="$(lines caught)/$(python3 -I -c 'import json,sys; print(len(json.load(open(sys.argv[1]))["outcomes"]))' "$tmp/two-out/mutants.out/outcomes.json")"
if [ "$got" = 'a t|1 /5' ]; then ok "merging again changes nothing"; else bad "second merge: $got"; fi
# cargo test (a local run) takes several names only after its own "--"; nextest takes them as they are
for tool in cargo nextest; do
  rm -rf "$tmp/two-out" && mkdir -p "$tmp/two-out"
  printf '%s' '[{"rc":0,"caught":["a"]}]' > "$tmp/plan"
  extra=()
  [ "$tool" = nextest ] && extra=(--test-tool nextest)
  FAKE_OUT="$tmp/two-out" FAKE_PLAN="$tmp/plan" "$two" custody,identity "$tmp/two-out" -- "$tmp/fake-mutants" ${extra[@]+"${extra[@]}"} > /dev/null 2>&1
  got="$(tr -d '"[] ' < "$tmp/two-out/calls")"
  want='--,--,custody,identity,--skip,echo_guard::'
  [ "$tool" = nextest ] && want='--test-tool,nextest,--,custody,identity,--,--skip,echo_guard::'
  if [ "$got" = "$want" ]; then ok "filters reach $tool"; else bad "filters for $tool: $got"; fi
done
two_run '[{"rc":0,"caught":["a"]}]'
if [ "$rc" -eq 0 ] && [ "$(wc -l < "$tmp/two-out/calls")" -eq 1 ] && [ "$(lines caught)" = 'a ' ]; then
  ok "no survivor, no second stage"; else bad "all caught: rc $rc"; fi
two_run '[{"rc":4,"missed":["x"]}]'
if [ "$rc" -eq 4 ] && [ "$(wc -l < "$tmp/two-out/calls")" -eq 1 ]; then
  ok "a failed first stage is the run's status"; else bad "failed first stage: rc $rc"; fi
two_run '[{"rc":2,"caught":["a"],"missed":["x"]},{"rc":4}]'
if [ "$rc" -eq 4 ] && [ "$(lines caught)" = 'a ' ]; then
  ok "a failed second stage fails the run and keeps what was caught"; else bad "failed second stage: rc $rc $(lines caught)"; fi
# the last stage (#3488): what the unit tests did not catch runs again against every test of the package
every() { # plan-json: one run with --every-test; sets rc
  rm -rf "$tmp/two-out" && mkdir -p "$tmp/two-out"
  printf '%s' "$1" > "$tmp/plan"
  FAKE_OUT="$tmp/two-out" FAKE_PLAN="$tmp/plan" "$two" --every-test custody "$tmp/two-out" -- "$tmp/fake-mutants" \
    --cargo-test-arg=--lib --cargo-test-arg --bin=klatch -j 2 --shard 1/4 -o "$tmp/two-out" > "$tmp/two-log" 2>&1
  rc=$?
}
state() { echo "$rc/$(lines caught)/$(lines missed)/$(lines timeout)/$(lines unchecked)"; }
every '[{"rc":2,"caught":["a"],"missed":["b","c","d"]},{"rc":2,"missed":["b","c","d"],"timeout":["t"]},{"rc":2,"caught":["b"],"missed":["c"],"timeout":["d"]},{"rc":3,"timeout":["d"]}]'
if [ "$(state)" = '2/a b /c /d t /' ]; then
  ok "a survivor the whole suite catches is not reported, and one that times out there twice is a timeout"; else bad "last stage: $(state) $(cat "$tmp/two-log")"; fi
got="$(sed -n 3p "$tmp/two-out/calls")"
if ! grep -q -- 'cargo-test-arg\|--shard' <<< "$got" && grep -q '"\^b\$"' <<< "$got" && ! grep -q '"\^t\$"' <<< "$got"; then
  ok "the last stage reruns only the survivors, with no limit on the test targets"; else bad "last stage arguments: $got"; fi
# in the checkout: a copied tree lacks files the whole suite reads (run 53000514103 failed its baseline on .github)
if grep -q -- '"--in-place"' <<< "$got" && ! grep -q '"-j"' <<< "$got"; then
  ok "the last stage runs in the checkout, not in copies"; else bad "last stage tree: $got"; fi
"$two" --merge --every-test "$tmp/two-out"
if [ "$(state)" = '2/a b /c /d t /' ]; then ok "merging the last stage again changes nothing"; else bad "merge again: $(state)"; fi
got="$(sed -n 4p "$tmp/two-out/calls")"
if grep -q '"\^d\$"' <<< "$got" && ! grep -q '"\^c\$"' <<< "$got" && grep -q -- '"--in-place"' <<< "$got"; then
  ok "only what timed out in the last stage is tried once more"; else bad "retry arguments: $got"; fi
# a timeout is retried once (#3491): what the second try finishes counts, and a cut off try leaves it unchecked
every '[{"rc":2,"missed":["d"]},{"rc":2,"missed":["d"]},{"rc":3,"timeout":["d"]},{"rc":0,"caught":["d"]}]'
if [ "$(state)" = '0/d ///' ]; then ok "a timeout the second try catches is caught"; else bad "retry caught: $(state)"; fi
every '[{"rc":2,"missed":["d"]},{"rc":2,"missed":["d"]},{"rc":3,"timeout":["d"]},{"rc":4}]'
if [ "$(state)" = '4////d ' ]; then ok "a failed second try leaves the timeout unchecked"; else bad "retry failed: $(state)"; fi
every '[{"rc":2,"missed":["d"]},{"rc":2,"missed":["d"]},{"rc":4,"timeout":["d"]}]'
if [ "$(state)" = '4////d ' ] && [ "$(wc -l < "$tmp/two-out/calls")" -eq 3 ]; then
  ok "no second try after a failed last stage"; else bad "retry after failure: $(state)"; fi
every '[{"rc":2,"caught":["a"],"missed":["b"]},{"rc":2,"missed":["b"]},{"rc":4}]'
if [ "$(state)" = '4/a ///b ' ]; then ok "a failed last stage leaves its survivors unchecked"; else bad "failed last stage: $(state)"; fi
every '[{"rc":2,"caught":["a"],"missed":["b","c"]},{"rc":4}]'
if [ "$(state)" = '4/a ///b c ' ] && [ "$(wc -l < "$tmp/two-out/calls")" -eq 2 ]; then
  ok "a failed second stage leaves every survivor of the first unchecked"; else bad "failed stage two: $(state)"; fi
# a run killed in its first stage never split: the merge in the summary step does
rm -rf "$tmp/two-out" && mkdir -p "$tmp/two-out/mutants.out" && echo k > "$tmp/two-out/mutants.out/missed.txt"
"$two" --merge --every-test "$tmp/two-out"
rc=0
if [ "$(state)" = '0////k ' ]; then ok "a run cut short reports its survivors as unchecked"; else bad "cut short: $(state)"; fi
every '[{"rc":2,"missed":["b"]},{"rc":2,"missed":["b"]},{"rc":0,"caught":["b"]}]'
if [ "$(state)" = '0/b ///' ]; then ok "all survivors caught by the whole suite: a clean run"; else bad "clean: $(state)"; fi

# shellcheck disable=SC2016 # the workflow's text is matched as written
if grep -q 'scripts/mutants-two-stage ${every\[@\]+"${every\[@\]}"} "$filters"' "$workflow" && grep -q 'scripts/mutants-two-stage --merge' "$workflow" \
  && grep -q 'proto/scripts/mutants-two-stage' "$mutants"; then
  ok "the workflow and a local run use both stages"; else bad "a run does not use the two stages"; fi

# a mutant build compiles only what it changed: the toolchain and cache actions turn incremental builds off (#3464)
run_env="$(sed -n '/- name: Run cargo-mutants/,/run: |/p' "$workflow")"
# the profile settings are the job's, set before the cache action: it keys on them, so what it restores was built the
# same way. Set on the run step only, the restored build was compiled again from the start
job_env="$(sed -n '/^  mutants:/,/^    steps:/p' "$workflow")"
if grep -q "CARGO_INCREMENTAL: '1'" <<< "$run_env" && grep -q "CARGO_PROFILE_DEV_DEBUG: '0'" <<< "$job_env" \
  && grep -q "CARGO_PROFILE_TEST_DEBUG: '0'" <<< "$job_env"; then
  ok "mutant builds are incremental, carry no debug info, and the cache keys on that"; else
  bad "mutant builds are not tuned: job $job_env run $run_env"; fi
# two copied trees at a time on a module run (#3471). The tests read repository files beside the copied workspace, so
# they are linked beside the copies; never .git, which would make every scratch directory look like part of a repository
step="$(sed -n '/- name: Run cargo-mutants/,/- name: Summary/p' "$workflow")"
# shellcheck disable=SC2016 # the workflow's text is matched as written
if grep -q 'where=(--in-place)' <<< "$step" && grep -q 'where=(-j 2)' <<< "$step" \
  && grep -q 'for f in "$GITHUB_WORKSPACE"/\*; do ln -sfn "$f" "$TMPDIR/' <<< "$step" \
  && grep -q 'args=("${where\[@\]}" --no-shuffle' <<< "$step"; then
  ok "a module run of the workflow mutates two copies at a time, with the repository beside them"; else
  bad "the workflow does not run two copies with the repository beside them"; fi
# a module run is split by default, and leaves runners for the pull request checks
dflt() { sed -n "/^      $1:/,/default:/s/^ *default: '\([0-9]*\)'.*/\1/p" "$workflow"; }
# the inputs are declared twice, by hand and for a calling workflow; both say the same
if [ "$(dflt shards | xargs)" = "4 4" ] && [ "$(dflt max_parallel | xargs)" = "4 4" ]; then
  ok "a module run defaults to four shards at once"; else bad "defaults: shards $(dflt shards) parallel $(dflt max_parallel)"; fi

# changed-code mode: only the mutants of code changed since a commit (cargo mutants --in-diff)
g="$tmp/repo" && mkdir -p "$g/proto/klatch/src" "$g/proto/scripts" "$g/docs"
cp "$mutants" "$g/proto/scripts/mutants"
gq() { git -C "$g" -c user.name=t -c user.email=t@t -c commit.gpgsign=false "$@" > /dev/null 2>&1; }
gq init && echo 'fn a() {}' > "$g/proto/klatch/src/a.rs" && echo one > "$g/docs/d.md" && gq add . && gq commit -m one
echo two > "$g/docs/d.md"
out="$("$g/proto/scripts/mutants" --diff HEAD 2>&1)"
rc=$?
if [ "$rc" -eq 0 ] && [ -z "$out" ]; then ok "--diff is empty when no source changed"; else bad "--diff with no source change: $rc $out"; fi
out="$(TMPDIR=/tmp MUTANTS_DIR="$tmp/none" "$g/proto/scripts/mutants" --since HEAD keys 2>&1)"
rc=$?
if [ "$rc" -eq 0 ] && grep -q 'no source changed since HEAD' <<< "$out" && [ ! -e "$tmp/none" ]; then
  ok "a run with nothing changed starts nothing"; else bad "--since with no change: $rc $out"; fi
echo 'fn a() { b() }' > "$g/proto/klatch/src/a.rs"
out="$("$g/proto/scripts/mutants" --diff HEAD 2>&1)"
if grep -q '^+++ b/klatch/src/a.rs$' <<< "$out" && ! grep -q 'docs/' <<< "$out"; then
  ok "--diff names sources as cargo-mutants sees them"; else bad "--diff paths: $out"; fi
for bad_ref in no-such-ref --output=x; do
  "$g/proto/scripts/mutants" --diff "$bad_ref" > /dev/null 2>&1
  rc=$?
  "$g/proto/scripts/mutants" --since "$bad_ref" keys > /dev/null 2>&1
  rc2=$?
  if [ "$rc" -eq 2 ] && [ "$rc2" -eq 2 ]; then ok "$bad_ref is refused"; else bad "$bad_ref was not refused ($rc, $rc2)"; fi
done
# shellcheck disable=SC2016 # the script's and the workflow's text are matched as written
if grep -q -- '--in-diff "$out/since.diff"' "$mutants" && grep -q 'scripts/mutants --diff "$SINCE"' "$workflow" \
  && [ "$(grep -c -- '--in-diff "$RUNNER_TEMP/since.diff"' "$workflow")" -eq 2 ] && grep -q "fetch-depth: \${{ inputs.since == '' && 1 || 0 }}" "$workflow"; then
  ok "a run and the Actions list and run pass the diff on"; else bad "the diff is not passed on"; fi

[ "$fails" -eq 0 ] && echo "test-mutants: all passed"
exit $((fails > 0))
