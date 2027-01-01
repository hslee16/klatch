#!/usr/bin/env bash
# Tests for proto/scripts/gate and proto/scripts/install-git-hook (#403). The gate is driven with a fake `cargo` that
# records what it was asked to run and fails on demand, so the order of the steps, stopping at the first failure and
# the replay hint are checked without a real build.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
gate="$here/gate"
# #2629: this script runs the gate many times; take the heavy-run lock once (the nested gates pass through) and run at a low priority
# shellcheck source=proto/scripts/lowload.sh
. "$here/lowload.sh"
lowload_apply
# #3496: a gate started from here must not start these tests again
export KLATCH_IN_TEST_SCRIPTS=1
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-gate-test.XXXXXX")"
# shellcheck disable=SC2016
lowload_lock_trap 'rm -rf "$work"'
lowload_lock_acquire "test-scripts.sh in $here" || exit 1
lowload_load_guard
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

# a fake cargo: logs "args | seed | cases" and fails when the arguments contain $FAKE_FAIL
real_cargo="$(command -v cargo || true)"
shim="$work/shim"; mkdir -p "$shim"
cat > "$shim/cargo" <<'SH'
#!/bin/sh
echo "$* | seed=${HEGEL_SEED:-} cases=${HEGEL_TEST_CASES:-}" >> "$FAKE_LOG"
# the licence notices check (#1034) reads the real dependency tree, so metadata, about and tree go to the real cargo (#1306)
case "$1" in metadata | about | tree) [ -n "$REAL_CARGO" ] && exec "$REAL_CARGO" "$@" ;; esac
case "$*" in *"$FAKE_FAIL"*) [ -n "$FAKE_FAIL" ] && { echo "fake failure in: $*"; [ -n "$FAKE_NOISE" ] && { echo '#[hegel::reproduce_failure("BLOBEARLY")]'; i=0; while [ $i -lt 120 ]; do echo "note line $i"; i=$((i + 1)); done; }; exit 1; } ;; esac
# the shuttle step fails when no test passed (#2895), so a passing fake shuttle run has to report one
case "$*" in *"shuttle_tests::"*) echo "test result: ok. 1 passed; 0 failed" ;; esac
exit 0
SH
chmod +x "$shim/cargo"
# fake node and npm (only where the real ones are, so the skip case still holds): step 14 would run npm ci on every passing gate
if command -v node > /dev/null 2>&1; then
  printf '#!/bin/sh\nexit 0\n' > "$shim/node"; cp "$shim/node" "$shim/npm"; chmod +x "$shim/node" "$shim/npm"
fi
# a stub for the release and shell checks of step 11 (#2942): they are every script test in the repository, minutes per gate
# shellcheck disable=SC2016
printf '#!/bin/sh\necho "REPO-CHECKS skip=${GATE_SKIP_SCRIPT_TESTS:-0} suites=[${GATE_SKIP_SUITES:-}]" >> "$FAKE_LOG"\n[ -z "$FAKE_CHECKS_FAIL" ] || { echo "stub repo checks failure"; exit 1; }\n' > "$work/repo-checks"
chmod +x "$work/repo-checks"
# a stub for the coordbench runner (#1471): the real fast subset takes over a minute, and these tests run the gate many times
printf 'import os, sys\nprint("stub coordbench runner")\nopen(os.environ["FAKE_LOG"], "a").write("COORDBENCH-RUNNER\\n") if os.environ.get("FAKE_LOG") else None\nsys.exit(0)\n' > "$work/cb-ok.py"
printf 'import sys\nprint("stub coordbench failure")\nsys.exit(1)\n' > "$work/cb-bad.py"
# a fixture copy of the gate takes the files the gate sources with it (#2942)
# Step 3 also calls a release script (#3264); a fixture gets a stub for it, ignored so that it is not an untracked file.
copy_gate() { # dir
  mkdir -p "$1" "$1/../../release" && cp "$gate" "$here/lowload.sh" "$1/" || return 1
  printf '#!/bin/sh\nexit 0\n' > "$1/../../release/run-remote-listeners.sh" && chmod +x "$1/../../release/run-remote-listeners.sh"
  printf '.gitignore\nrun-remote-listeners.sh\n' > "$1/../../release/.gitignore"
}
run_gate() { # fail-pattern, args...
  FAKE_LOG="$work/log"; : > "$FAKE_LOG"
  FAKE_FAIL="$1"; shift
  # --allow-dirty: these tests run in whatever checkout they are in, which may have uncommitted changes (#763)
  env PATH="$shim:$PATH" GATE_FULL="${GATE_FULL:-1}" GATE_SCOPE_RUNNER="${GATE_SCOPE_RUNNER:-}" GATE_COORDBENCH_RUNNER="${GATE_COORDBENCH_RUNNER:-$work/cb-ok.py}" GATE_TIMES="${GATE_TIMES:-}" GATE_REPO_CHECKS_RUNNER="$work/repo-checks" FAKE_CHECKS_FAIL="${FAKE_CHECKS_FAIL:-}" GATE_CHEAP_LIST_RUNNER="${GATE_CHEAP_LIST_RUNNER:-}" FAKE_CHEAP_FAIL="${FAKE_CHEAP_FAIL:-}" FAKE_NOISE="${FAKE_NOISE:-}" GATE_SCRIPT_TESTS_RUNNER="${GATE_SCRIPT_TESTS_RUNNER:-}" KLATCH_IN_TEST_SCRIPTS="${KLATCH_IN_TEST_SCRIPTS-1}" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="$FAKE_FAIL" REAL_CARGO="$real_cargo" "$gate" --allow-dirty "$@" > "$work/out" 2>&1
}

# #3115: the gate skips the Rust steps for a change that cannot touch them. gate-scope is replaced by stubs that print its answer.
printf '#!/bin/sh\necho "rust: no (stub: nothing Rust reads changed)"\n' > "$work/scope-no"
printf '#!/bin/sh\necho "rust: yes (stub: a Rust file changed)"\n' > "$work/scope-yes"
printf '#!/bin/sh\necho "garbage"\nexit 3\n' > "$work/scope-bad"
# stubs that also answer the --tools question (#3115): scope-tools-no says the script tests may be skipped, scope-tools-yes not
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in --tools) echo "tools: no (stub: only a Rust source changed)" ;; *) echo "rust: yes (stub: a Rust file changed)" ;; esac\n' > "$work/scope-tools-no"
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in --tools) echo "tools: yes (stub: a script changed)" ;; *) echo "rust: yes (stub: a Rust file changed)" ;; esac\n' > "$work/scope-tools-yes"
chmod +x "$work/scope-no" "$work/scope-yes" "$work/scope-bad" "$work/scope-tools-no" "$work/scope-tools-yes"
rust_steps="clippy|--no-default-features|jev-http|nextest run|test --workspace|--test identity|deny --manifest-path|run-test-clock|--test properties|shuttle|publish"

if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-no" run_gate ""; then
  skipped="$(grep -c 'skipped (no Rust-relevant change' "$work/out")"
  if grep -q "gate: scope: rust: no" "$work/out" && [ "$skipped" -ge 10 ] && grep -q "GATE PASSED" "$work/out" && grep -q "\[16/16\]" "$work/out" \
    && grep -q "^fmt" "$work/log" && ! grep -qE "$rust_steps" "$work/log" && grep -q "^REPO-CHECKS" "$work/log" && grep -q "^COORDBENCH-RUNNER" "$work/log"; then
    ok "a scope of rust: no skips the Rust steps ($skipped, each named with its reason), still runs fmt, the repository checks and coordbench, and counts 16 steps (#3115)"
  else bad "scope no: skipped=$skipped // $(cat "$work/log") // $(cat "$work/out")"; fi
else bad "the gate failed with scope rust: no: $(cat "$work/out")"; fi

if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-yes" run_gate "" && ! grep -q "skipped (no Rust-relevant change" "$work/out" && grep -qE "clippy" "$work/log" && grep -q "gate: scope: rust: yes" "$work/out"; then ok "a scope of rust: yes runs every step (#3115)"; else bad "scope yes: $(cat "$work/out")"; fi

# GATE_TIMES=<file> (#3105): one tab separated line per step, in order: step number, name, ok|skipped|FAILED, seconds, short commit,
# one minute load average. Off when unset. A skipped step is a line too, so a record always has the same 16 names.
rm -f "$work/times"
if GATE_TIMES="$work/times" GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-no" run_gate "" \
  && [ "$(grep -c . "$work/times")" -eq 16 ] && [ "$(cut -f1 "$work/times" | tr '\n' ' ')" = "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 " ] \
  && [ "$(cut -f3 "$work/times" | grep -c '^skipped$')" -ge 10 ] && [ "$(cut -f3 "$work/times" | grep -c '^ok$')" -ge 4 ] \
  && awk -F'\t' 'NF != 6 || $4 !~ /^[0-9]+$/ || $5 !~ /^[0-9a-f]+$/ || $6 !~ /^[0-9]+([.,][0-9]+)?$/ { exit 1 }' "$work/times" \
  && [ "$(cut -f2 "$work/times" | sed -n 1p)" = "fmt" ]; then
  ok "GATE_TIMES records one line per step (number, name, ok or skipped, seconds, commit, load), skipped steps included (#3105)"
else bad "gate times: $(head -20 "$work/times" 2>&1) // $(tail -5 "$work/out")"; fi
rm -f "$work/times"
# #3125: the biggest independent script tests of step 11 run two at a time. GATE_TOGETHER_RUNNER is the test seam: the gate runs
# `check_together` on two invocations of that runner (named one and two), which log their start and end.
# shellcheck disable=SC2016
printf '#!/bin/sh\necho "start $1" >> "$FAKE_LOG"\necho "output of $1"\n/bin/sleep 2\necho "end $1" >> "$FAKE_LOG"\ncase " $FAKE_TOGETHER_FAIL " in *" $1 "*) exit 1 ;; esac\nexit 0\n' > "$work/together-stub"
chmod +x "$work/together-stub"
rm -f "$work/together.log"
if GATE_TOGETHER_RUNNER="$work/together-stub" GATE_LOG="$work/together.log" GATE_FULL=1 run_gate "" \
  && [ "$(grep -n '^start' "$work/log" | tail -2 | cut -d: -f1 | tr '\n' ' ')" != "" ] \
  && [ "$(grep -E '^(start|end) (one|two)$' "$work/log" | sed -n 1,2p | cut -d' ' -f1 | sort -u)" = "start" ] \
  && [ "$(grep -c '^### exit status' "$work/together.log")" -eq 2 ] \
  && [ "$(grep '^###' "$work/together.log" | awk '{print $2}' | sed -n 1,4p | tr '\n' ' ')" = "$work/together-stub exit $work/together-stub exit " ]; then
  ok "check_together starts both checks before either ends, and their GATE_LOG blocks stay whole (#3125)"
else bad "together: $(grep -E '^(start|end)' "$work/log") // $(grep '^###' "$work/together.log" 2>&1)"; fi
if FAKE_TOGETHER_FAIL=two GATE_TOGETHER_RUNNER="$work/together-stub" GATE_FULL=1 run_gate ""; then bad "the gate passed with a failing paired check"
elif grep -q "^end one" "$work/log" && grep -q "^end two" "$work/log" && grep -q "check failed (exit status 1)" "$work/out" && grep -q "output of two" "$work/out"; then
  ok "a failing paired check fails the gate, the other one still finishes, and the failure shows its output (#3125)"
else bad "together fail: $(cat "$work/log") // $(tail -12 "$work/out")"; fi

# #3105: the cheap release checks run two at a time, in list order, an odd last one alone, and a failing pair stops the rest.
# shellcheck disable=SC2016
printf '#!/bin/sh\n[ "$1" = --list ] && { echo "$0 a"; echo "$0 b"; echo "$0 c"; echo "$0 d"; echo "$0 e"; exit 0; }\necho "start $1" >> "$FAKE_LOG"\n/bin/sleep 2\necho "end $1" >> "$FAKE_LOG"\ncase " $FAKE_CHEAP_FAIL " in *" $1 "*) exit 1 ;; esac\nexit 0\n' > "$work/cheap-stub"
chmod +x "$work/cheap-stub"
if GATE_CHEAP_LIST_RUNNER="$work/cheap-stub" GATE_FULL=1 run_gate "" \
  && [ "$(grep -E '^(start|end) ' "$work/log" | sed -n 1,2p | sort | tr '\n' ' ')" = "start a start b " ] \
  && [ "$(grep -c '^end' "$work/log")" -eq 5 ] && [ "$(grep -E '^(start|end) ' "$work/log" | sed -n 9,10p | tr '\n' ' ')" = "start e end e " ]; then
  ok "the cheap release checks run two at a time and an odd last one alone (#3105)"
else bad "cheap pairs: $(tr '\n' ' ' < "$work/log") // $(tail -5 "$work/out")"; fi
if FAKE_CHEAP_FAIL=b GATE_CHEAP_LIST_RUNNER="$work/cheap-stub" GATE_FULL=1 run_gate ""; then bad "the gate passed with a failing cheap check"
elif ! grep -q "start c" "$work/log" && grep -q "end a" "$work/log"; then ok "a failing cheap check fails the gate and the later pairs do not start (#3105)"
else bad "cheap fail: $(tr '\n' ' ' < "$work/log")"; fi

# #3498: the fragment format checks of the list run before the first Rust step, once, so a bad fragment fails in seconds.
# shellcheck disable=SC2016
printf '#!/bin/sh\necho "FRAGMENTS $1" >> "$FAKE_LOG"\n[ -z "$FAKE_FRAGMENTS_FAIL" ] || { echo "stub bad fragment"; exit 1; }\n' > "$work/demo-fragments.sh"
# shellcheck disable=SC2016
printf '#!/bin/sh\n[ "$1" = --list ] && { echo "%s check"; exit 0; }\n' "$work/demo-fragments.sh" > "$work/fragment-list"
chmod +x "$work/demo-fragments.sh" "$work/fragment-list"
if GATE_CHEAP_LIST_RUNNER="$work/fragment-list" GATE_FULL=1 run_gate "" \
  && [ "$(grep -c '^FRAGMENTS check' "$work/log")" -eq 1 ] && [ "$(grep -E '^(FRAGMENTS|fmt)' "$work/log" | sed -n 1p)" = "FRAGMENTS check" ]; then
  ok "the fragment checks run before the first Rust step, and only once (#3498)"
else bad "fragments first: $(tr '\n' ' ' < "$work/log") // $(tail -5 "$work/out")"; fi
if FAKE_FRAGMENTS_FAIL=1 GATE_CHEAP_LIST_RUNNER="$work/fragment-list" GATE_FULL=1 run_gate ""; then bad "the gate passed with a bad fragment"
elif grep -q "stub bad fragment" "$work/out" && grep -q "FAILED before step 1: fragment format" "$work/out" && ! grep -q "^fmt" "$work/log"; then
  ok "a bad fragment fails the gate before any Rust step (#3498)"
else bad "fragment fail: $(tr '\n' ' ' < "$work/log") // $(tail -5 "$work/out")"; fi

# GATE_CHECK_TIMES=<file> (#3105, #3125): one tab separated line per check run through the watchdog, so step 11 can be read
# check by check: seconds, exit status, one minute load average, the command. Off when unset.
rm -f "$work/ctimes"
if GATE_CHECK_TIMES="$work/ctimes" GATE_FULL=1 run_gate "" \
  && [ "$(grep -c . "$work/ctimes")" -ge 1 ] \
  && awk -F'\t' 'NF != 4 || $1 !~ /^[0-9]+$/ || $2 !~ /^[0-9]+$/ || $3 !~ /^[0-9]+([.,][0-9]+)?$/ || $4 == "" { exit 1 }' "$work/ctimes" \
  && grep -q "repo-checks" "$work/ctimes"; then
  ok "GATE_CHECK_TIMES records one line per watchdog check (seconds, status, load, command) (#3105)"
else bad "check times: $(cat "$work/ctimes" 2>&1)"; fi
rm -f "$work/ctimes"
if GATE_FULL=1 run_gate "" && [ ! -e "$work/ctimes" ]; then ok "with GATE_CHECK_TIMES unset no check record is written (#3105)"; else bad "a check times file appeared without GATE_CHECK_TIMES"; fi
if GATE_FULL=1 run_gate "" && [ ! -e "$work/times" ]; then ok "with GATE_TIMES unset the gate writes no record (#3105)"; else bad "a times file appeared without GATE_TIMES"; fi
if GATE_TIMES="$work/times" GATE_FULL=1 run_gate "--layer fault"; then bad "the gate passed with a failing step"; elif [ "$(tail -1 "$work/times" | cut -f3)" = "FAILED" ]; then ok "a failed step is the last line of the record, marked FAILED (#3105)"; else bad "failed step not recorded: $(cat "$work/times" 2>&1)"; fi
rm -f "$work/times"

# the script tests of step 11 (#3115): skipped only when the scope says tools: no; a full Rust run can still skip them
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-tools-no" run_gate "" && grep -q "gate: scope: tools: no" "$work/out" && grep -q "^REPO-CHECKS skip=1" "$work/log"; then
  ok "a tools scope of no tells step 11 to skip the script tests and the gate says so (#3115)"
else bad "tools no: $(cat "$work/log") // $(cat "$work/out")"; fi
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-tools-yes" run_gate "" && grep -q "^REPO-CHECKS skip=0" "$work/log"; then ok "a tools scope of yes runs every script test (#3115)"
else bad "tools yes: $(cat "$work/log")"; fi
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-no" run_gate "" && grep -q "^REPO-CHECKS skip=0" "$work/log"; then ok "a tools answer the gate cannot read runs every script test (#3115)"
else bad "tools unreadable: $(cat "$work/log")"; fi
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-tools-no" run_gate "" --full && grep -q "^REPO-CHECKS skip=0" "$work/log"; then ok "--full runs every script test even when the tools scope says no (#3115)"
else bad "tools full: $(cat "$work/log")"; fi
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-no" run_gate "" --full && ! grep -q "skipped (no Rust-relevant change" "$work/out" && grep -qE "clippy" "$work/log"; then ok "--full runs every step although the scope says rust: no (#3115)"; else bad "--full: $(cat "$work/out")"; fi

if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-bad" run_gate "" && ! grep -q "skipped (no Rust-relevant change" "$work/out" && grep -qE "clippy" "$work/log" && grep -q "full run" "$work/out"; then ok "a scope answer the gate cannot read means a full run, never a skip (#3115)"; else bad "bad scope: $(cat "$work/out")"; fi

if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-no" run_gate "--layer fault" ; then bad "the gate passed although a bench run failed with the Rust steps skipped"; else
  if grep -q "FAILED at step 13: bench scenarios" "$work/out"; then ok "a step that still runs fails the gate at its own number when the Rust steps are skipped (#3115)"; else bad "failure number: $(cat "$work/out")"; fi
fi

# the other suites (#3113): skipped only when the Rust steps are and the answer to --suites names them
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in --suites) echo "suites: skip bench typescript (stub: nothing they read changed)" ;; *) echo "rust: no (stub: nothing Rust reads changed)" ;; esac\n' > "$work/scope-suites"
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in --suites) echo "suites: skip coordbench (stub: nothing it reads changed)" ;; *) echo "rust: yes (stub: a Rust file changed)" ;; esac\n' > "$work/scope-suites-rust"
chmod +x "$work/scope-suites" "$work/scope-suites-rust"
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-suites" run_gate "" && grep -q "bench scenarios (functional, fault) *skipped (nothing it reads changed" "$work/out" && grep -q "TypeScript client tests .*skipped (nothing it reads changed" "$work/out" && grep -q "coordbench tests (fast subset) *ok" "$work/out" && ! grep -q "^run -p klatch-bench" "$work/log" && grep -q "\[16/16\]" "$work/out"; then ok "a suite the change cannot reach is skipped, says so, and the others run (#3113)"; else bad "suite skip: $(cat "$work/out") // $(cat "$work/log")"; fi
# step 11 is told the same skipped suites, and runs its Python client and experiment tests through suite_check
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in --suites) echo "suites: skip python experiments (stub: nothing they read changed)" ;; *) echo "rust: no (stub: nothing Rust reads changed)" ;; esac\n' > "$work/scope-step11"
chmod +x "$work/scope-step11"
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-step11" run_gate "" && grep -q "^REPO-CHECKS .*suites=\[ python experiments \]" "$work/log" && GATE_FULL=1 run_gate "" && grep -q "^REPO-CHECKS .*suites=\[ \]" "$work/log"; then ok "step 11 is told which suites to skip, and none under --full (#3113)"; else bad "step 11 suites: $(cat "$work/log")"; fi
missing=""
for c in "clients/python" experiments/gates/ experiments/variance/ experiments/dm-adoption/ experiments/adoption/test_adoption experiments/adoption/test_runner; do
  suite=experiments; [ "$c" = clients/python ] && suite=python
  grep -q "suite_check $suite [^\"]*$c" "$gate" || missing="$missing $c"
done
if [ -z "$missing" ]; then ok "the Python client and experiment tests of step 11 are skippable by suite (#3113)"; else bad "not through suite_check:$missing"; fi
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-suites-rust" run_gate "" && grep -q "coordbench tests (fast subset) *ok" "$work/out"; then ok "a change that needs the Rust steps runs every suite (#3113)"; else bad "rust change skipped a suite: $(cat "$work/out")"; fi
if GATE_FULL=0 GATE_SCOPE_RUNNER="$work/scope-suites" run_gate "" --full && ! grep -q "nothing it reads changed" "$work/out"; then ok "--full runs every suite (#3113)"; else bad "--full suites: $(cat "$work/out")"; fi

# the seed the gate must derive from this commit
sha="$(git -C "$repo" rev-parse --short=8 HEAD)"
want_seed=$((16#$sha))

if "$gate" --help > "$work/out" 2>&1 && grep -q "Usage" "$work/out"; then ok "--help prints usage and exits 0"; else bad "--help"; fi
if "$gate" --no-such-flag > "$work/out" 2>&1; then bad "an unknown flag was accepted"; elif [ "$?" -eq 2 ]; then ok "an unknown flag exits 2"; else bad "unknown flag exit code"; fi

if run_gate "clippy" ; then bad "the gate passed although clippy failed"; else
  if grep -q "fmt" "$work/log" && grep -q "clippy" "$work/log" && ! grep -q "test --workspace" "$work/log" && grep -q "FAILED at step 2" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "it stops at the first failing step (clippy, step 2) and runs nothing after it"; else bad "stop at first failure: $(cat "$work/log") // $(cat "$work/out")"; fi
fi

if run_gate "--test properties"; then bad "the gate passed although a property failed"; else
  if grep -q "FAILED at step" "$work/out" && grep -q "HEGEL_SEED=$want_seed" "$work/out" && grep -q "reproduce_failure" "$work/out"; then ok "a failing property prints the seed to replay it (derived from the commit) and mentions the blob"; else bad "replay hint: $(cat "$work/out")"; fi
fi

# #2629: the gate caps test threads and cargo jobs by default; KLATCH_FULL_SPEED=1 restores the plain commands
# A set thread cap and no load wait: on a quiet machine the default cap is lifted, and under a full speed parent (the nightly
# run) the nested gate would look at the load itself
KLATCH_FULL_SPEED=0 KLATCH_TEST_THREADS=3 KLATCH_LOAD_WAIT_SECS=0 run_gate "--test properties" > /dev/null
if grep -q "nextest run --workspace --locked --test-threads 3" "$work/log" && grep -q "test --workspace --doc --locked -- --test-threads=3" "$work/log" && grep -q -- "--test crypto -- --test-threads=3" "$work/log"; then ok "the gate passes a test thread cap to nextest, the doctests and the property tests (#2629)"; else bad "thread cap missing: $(cat "$work/log")"; fi
KLATCH_FULL_SPEED=1 run_gate "--test properties" > /dev/null
if ! grep -q -- "--test-threads" "$work/log" && grep -q "^nextest run --workspace --locked | " "$work/log"; then ok "KLATCH_FULL_SPEED=1 runs the gate's cargo commands without a thread cap (#2629)"; else bad "full speed log: $(cat "$work/log")"; fi

# #2629: a gate waits for the heavy-run lock another process holds, never kills it, and fails clearly instead of hanging; it
# releases its own lock when it ends. (The lock this script holds is hidden from these runs so the gate takes its own.)
/bin/sleep 60 & holder=$!
mkdir -p "$work/gate.lock.d"; printf '%s\n' "$holder" > "$work/gate.lock.d/pid"; printf 'pid=%s since=01:02:03 label=another gate\n' "$holder" > "$work/gate.lock.d/info"
if ( unset KLATCH_HEAVY_LOCK_HOLDER; KLATCH_FULL_SPEED=0 KLATCH_LOAD_WAIT_SECS=0 KLATCH_HEAVY_LOCK_DIR="$work/gate.lock.d" KLATCH_HEAVY_WAIT_SECS=1 KLATCH_HEAVY_POLL_SECS=0.2 run_gate "" ); then bad "the gate ran although another process holds the heavy-run lock (#2629)"; else
  if grep -q "held by pid $holder" "$work/out" && grep -q "nothing was killed" "$work/out" && [ ! -s "$work/log" ] && kill -0 "$holder" 2> /dev/null; then ok "a gate gives up with a clear message while another process holds the lock, runs nothing and kills nobody (#2629)"; else bad "gate lock wait: $(cat "$work/out") // $(cat "$work/log")"; fi
fi
kill -9 "$holder" 2> /dev/null; wait "$holder" 2> /dev/null
if ( unset KLATCH_HEAVY_LOCK_HOLDER; KLATCH_FULL_SPEED=0 KLATCH_LOAD_WAIT_SECS=0 KLATCH_HEAVY_LOCK_DIR="$work/gate.lock.d" run_gate "--test properties" ); then bad "setup: the gate should have failed at the properties step"; fi
if grep -q "stale" "$work/out" && grep -q "FAILED at step" "$work/out" && [ ! -e "$work/gate.lock.d" ]; then ok "a gate takes over a lock whose holder is gone, and releases it when it fails (#2629)"; else bad "gate stale lock: $(cat "$work/out"); lock: $(ls "$work/gate.lock.d" 2>&1)"; fi
( unset KLATCH_HEAVY_LOCK_HOLDER; KLATCH_FULL_SPEED=0 KLATCH_LOAD_WAIT_SECS=0 KLATCH_HEAVY_LOCK_DIR="$work/gate.lock.d" run_gate "--test properties" ) > /dev/null
if [ ! -e "$work/gate.lock.d" ]; then ok "the lock is not left behind after a gate that passes through every step up to a failure (#2629)"; else bad "lock left after second run"; fi

# #2942: the tests' gates replace step 11 with a stub, the gate says so, and a failing stub fails that step
run_gate ""
if grep -q "^REPO-CHECKS" "$work/log" && grep -q "GATE_REPO_CHECKS_RUNNER is set" "$work/out"; then ok "GATE_REPO_CHECKS_RUNNER replaces the release and shell checks, and the gate says so (#2942)"; else bad "repo checks seam: $(cat "$work/out")"; fi
if FAKE_CHECKS_FAIL=1 run_gate ""; then bad "the gate passed although the replaced release and shell checks failed (#2942)"; else
  if grep -q "FAILED at step 11: release and shell checks" "$work/out" && grep -q "stub repo checks failure" "$work/out"; then ok "a failing runner fails the gate at step 11 (#2942)"; else bad "repo checks failure: $(tail -n 12 "$work/out")"; fi
fi

# #1471: the coordbench tests are a gate step of their own; a failing runner fails the gate there, a passing one lets it pass
if GATE_COORDBENCH_RUNNER="$work/cb-bad.py" run_gate ""; then bad "the gate passed although the coordbench runner failed"; else
  if grep -q "FAILED at step 12: coordbench tests" "$work/out" && grep -q "stub coordbench failure" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a failing coordbench runner fails the gate at step 12 and shows its output (#1471)"; else bad "coordbench step: $(tail -n 12 "$work/out")"; fi
fi
if run_gate "" && grep -q "coordbench tests (fast subset)" "$work/out" && grep -q "\[12/16\]" "$work/out"; then ok "the gate has 16 steps and step 12 is the coordbench tests (#1471)"; else bad "step list: $(cat "$work/out")"; fi

# #1615: a fresh worktree has no klatch-bench binary, which the store-export tests need: the gate builds it before the runner
run_gate ""
bl="$(grep -n -- "^build -p klatch-bench --locked" "$work/log" | sed -n 1p | cut -d: -f1)"
rl="$(grep -n "^COORDBENCH-RUNNER" "$work/log" | sed -n 1p | cut -d: -f1)"
if [ -n "$bl" ] && [ -n "$rl" ] && [ "$bl" -lt "$rl" ]; then ok "the gate builds klatch-bench before the coordbench runner starts (#1615)"; else bad "klatch-bench build order: build line=$bl runner line=$rl: $(cat "$work/log")"; fi
if run_gate "build -p klatch-bench"; then bad "the gate passed although the klatch-bench build failed (#1615)"; else
  if grep -q "FAILED at step 12: coordbench tests" "$work/out" && grep -q "fake failure in: build -p klatch-bench" "$work/out" && ! grep -q "stub coordbench runner" "$work/out"; then ok "a failing klatch-bench build fails the gate at step 12 and the runner does not start (#1615)"; else bad "bench build failure: $(tail -n 12 "$work/out")"; fi
fi

# #2438: the non-timing bench layers (functional and fault) are a gate step of their own, step 13; scale is the timing layer and stays manual
if run_gate "" && grep -q "bench scenarios (functional, fault)" "$work/out" && grep -q "\[13/16\]" "$work/out" && grep -q "^run -p klatch-bench --locked -- --layer functional" "$work/log" && grep -q "^run -p klatch-bench --locked -- --layer fault" "$work/log" && ! grep -q -- "--layer scale" "$work/log"; then ok "the gate has 16 steps and step 13 runs the functional and fault bench layers, not scale (#2438)"; else bad "bench step: $(cat "$work/out") // $(cat "$work/log")"; fi
if run_gate "--layer fault"; then bad "the gate passed although a bench layer failed (#2438)"; else
  if grep -q "FAILED at step 13: bench scenarios" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a failing bench layer fails the gate at step 13 (#2438)"; else bad "bench failure: $(tail -n 12 "$work/out")"; fi
fi

# #1596: SIGHUP ignored on entry (nohup) is warned about at the top of the gate; a normal start prints no warning
( trap '' HUP; run_gate "" ); hup_out="$(cat "$work/out")"
hup_first="$(printf '%s\n' "$hup_out" | sed -n 1p)"
if [[ "$hup_first" == *"warning: SIGHUP is ignored"* ]]; then ok "a gate started with SIGHUP ignored warns about it on its first line (#1596)"; else bad "no SIGHUP warning: $(printf '%s\n' "$hup_out" | sed -n 1,3p)"; fi
if [ "$(sh -c 'kill -HUP $$ 2> /dev/null; echo ignored')" = ignored ]; then ok "(this run has SIGHUP ignored itself, so the no-warning case is not checked)"; else
  run_gate ""
  if grep -q "SIGHUP is ignored" "$work/out"; then bad "the gate warned about SIGHUP although it is not ignored"; else ok "a gate started normally prints no SIGHUP warning (#1596)"; fi
fi
# #1596: the ask-supervisor test waits for a stopped supervisor with a bound: a stub that ignores TERM and HUP fails fast, naming SIGHUP
t0=$SECONDS
ASKSUP_TEST_SELFCHECK=1 bash "$here/test-ask-supervisor.sh" > "$work/out" 2>&1; rc=$?
if [ "$rc" -ne 0 ] && grep -q "FAIL .*did not stop within 2 s.*SIGHUP" "$work/out" && [ $((SECONDS - t0)) -le 20 ]; then ok "the supervisor test's wait is bounded: a process that ignores TERM fails in $((SECONDS - t0)) s and names SIGHUP (#1596)"; else bad "bounded wait rc=$rc: $(cat "$work/out")"; fi

# #829: a long failing output (a model's note trace) pushes the blob out of the last 50 lines the gate shows; the gate
# must still print the blob line and keep the full output in a file it names, so the failure can be replayed later
if FAKE_NOISE=1 run_gate "--test properties"; then bad "the gate passed although a property failed (noisy)"; else
  kept="$(sed -n 's/^Full output of the failed step kept in: //p' "$work/out" | sed -n 1p)"
  if grep -q 'BLOBEARLY' "$work/out" && [ -n "$kept" ] && [ -f "$kept" ] && grep -q 'note line 0' "$kept" && grep -q 'BLOBEARLY' "$kept"; then ok "a long failing property output still shows the blob line and keeps the full output in a named file"; else bad "blob/kept log: kept='$kept' $(tail -n 12 "$work/out")"; fi
  rm -f "${kept:-/nonexistent}"
fi

run_gate ""
if grep -q "GATE PASSED" "$work/out" && grep -q "seed=$want_seed" "$work/log"; then ok "with everything passing it says so, and every cargo step ran with the commit's seed"; else bad "pass: $(cat "$work/out")"; fi
steps=$(grep -c "^" "$work/log")
order_ok=1
prev=0
for pat in "fmt" "clippy" "test --workspace" "deny" "test-clock" "--test properties"; do
  n=$(grep -n -- "$pat" "$work/log" | sed -n 1p | cut -d: -f1)
  if [ -z "${n:-}" ] || [ "$n" -le "$prev" ]; then order_ok=0; echo "    step '$pat' out of order or missing (line ${n:-none}, after $prev)"; fi
  prev=${n:-$prev}
done
if [ "$order_ok" -eq 1 ]; then ok "the steps run in order: fmt, clippy, tests, deny, test-clock, properties ($steps cargo calls)"; else bad "step order"; fi

# every command of release/test-clock.list, the list CI runs too, is in the gate (#2447): it ran only one of three
run_gate ""
missing=0
while IFS= read -r line; do
  grep -qF -- "test -p klatch --features test-clock --locked $line |" "$work/log" || { missing=1; echo "    not run: $line"; }
done < <(awk '/^(--test )/' "$repo/release/test-clock.list" 2> /dev/null)
if [ "$missing" -eq 0 ] && grep -q -- "--test golden_admin_audit" "$work/log" && grep -q -- "--test worker .*a_credential_that_is_used" "$work/log" && grep -q -- "--test no_plaintext" "$work/log"; then ok "the gate runs every test-clock command CI runs (#2447)"; else bad "test-clock commands missing: $(grep test-clock "$work/log")"; fi
if run_gate "--test golden_admin_audit"; then bad "the gate passed although the admin audit golden failed (#2447)"; else
  if grep -q "FAILED at step 8: test-clock build tests" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a failing admin audit golden fails the gate at the test-clock step (#2447)"; else bad "golden step: $(tail -n 12 "$work/out")"; fi
fi

# the CI step "the client feature and the bare build compile on their own" is in the gate (#910): a module missing its
# cfg attribute breaks only those builds, so a failure in either must fail the gate and say so
for pat in "--features client" "--no-default-features --locked"; do
  if run_gate "$pat"; then bad "the gate passed although the build '$pat' failed (#910)"; else
    if grep -q "FAILED at step" "$work/out" && grep -q "feature and bare builds" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a failing '$pat' build fails the gate at its own step (#910)"; else bad "build step '$pat': $(cat "$work/out")"; fi
  fi
done
run_gate ""
if grep -q -- "build -p klatch --no-default-features --features client --locked" "$work/log" && grep -q -- "build -p klatch --no-default-features --locked" "$work/log"; then ok "the gate runs the client-feature build and the bare build, as CI does (#910)"; else bad "builds missing: $(cat "$work/log")"; fi

# the CI steps the gate used to skip (#1034): the crates.io dry run is in the gate (and, with --allow-dirty as the tests
# pass it, packages the dirty tree), and a failure there fails the gate at its own step
run_gate ""
if grep -q -- "publish --dry-run --locked -p klatch --allow-dirty" "$work/log"; then ok "the gate runs the crates.io dry run, as CI does (#1034)"; else bad "publish dry run missing: $(cat "$work/log")"; fi
if run_gate "publish --dry-run"; then bad "the gate passed although the publish dry run failed (#1034)"; else
  if grep -q "FAILED at step" "$work/out" && grep -q "crates.io dry run" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a failing publish dry run fails the gate at its own step (#1034)"; else bad "publish step: $(cat "$work/out")"; fi
fi
# the other CI-only steps run when their tool is installed and say they were skipped when it is not
run_gate ""
if command -v node > /dev/null 2>&1; then
  if grep -q "TypeScript client tests *ok" "$work/out"; then ok "with node installed the gate runs the TypeScript tests, as CI does (#1034)"; else bad "typescript step: $(cat "$work/out")"; fi
else
  if grep -q "TypeScript client tests .*skipped (node is not installed; CI runs it)" "$work/out"; then ok "without node the TypeScript step is skipped and says so (#1034)"; else bad "typescript skip: $(cat "$work/out")"; fi
fi
if command -v cargo-about > /dev/null 2>&1; then
  if grep -q "licence notices *ok" "$work/out"; then ok "with cargo-about installed the gate checks the licence notices, as CI does (#1034)"; else bad "notices step: $(cat "$work/out")"; fi
else
  if grep -q "licence notices .*skipped (cargo-about is not installed; CI runs it)" "$work/out"; then ok "without cargo-about the notices step is skipped and says so (#1034)"; else bad "notices skip: $(cat "$work/out")"; fi
fi

# the workspace tests use nextest, then the doctests, as CI does (#1331); without nextest the gate says so and uses cargo test
run_gate ""
if grep -q "^nextest run --workspace --locked" "$work/log" && grep -q "^test --workspace --doc --locked" "$work/log" && ! grep -qE "^test --workspace --locked (\||-- )" "$work/log"; then ok "with nextest the gate runs nextest and the doctests, as CI does (#1331)"; else bad "nextest step: $(cat "$work/log")"; fi
run_gate "nextest --version"
if grep -q "workspace tests *ok" "$work/out" && grep -q "cargo-nextest is not installed" "$work/out" && grep -qE "^test --workspace --locked (\||-- )" "$work/log" && ! grep -q "^nextest run" "$work/log"; then ok "without nextest the gate prints a notice and falls back to cargo test (#1331)"; else bad "nextest fallback: $(cat "$work/out")"; fi
if run_gate "nextest run"; then bad "the gate passed although nextest failed (#1331)"; else
  if grep -q "FAILED at step" "$work/out" && grep -q "workspace tests" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a failing nextest run fails the gate at the workspace tests step (#1331)"; else bad "nextest failure: $(cat "$work/out")"; fi
fi

run_gate "" --long
if grep -q "cases=5000" "$work/log"; then ok "--long raises the case budget"; else bad "--long: $(cat "$work/log")"; fi
run_gate ""
if grep -q "cases=500" "$work/log"; then ok "the default budget is small"; else bad "default budget: $(cat "$work/log")"; fi
# #3240, #3300: the properties that live in the lib run in the properties step too, at the same case budget; a renamed one
# would be filtered to nothing and pass, so each name must still be a test in the source
lib_props="a_database_of_any_older_version the_indexed_reads_of_the_queue the_queue_answers_as_a_plain_list"
for name in $lib_props; do
  if grep -E -- "--lib.* $name.*cases=500\$" "$work/log" > /dev/null && grep -rq "fn $name" "$here/../klatch/src"; then ok "the properties step runs the lib property $name at the gate budget (#3240)"; else bad "lib property $name: $(grep -e --lib "$work/log")"; fi
done

# ---- the gate checks the commit, not the working tree (#763): in a throwaway repository with a commit
g="$work/grepo"; copy_gate "$g/proto/scripts"; git -C "$g" init -q
printf 'one\n' > "$g/tracked.txt"
git -C "$g" add tracked.txt proto/scripts/gate proto/scripts/lowload.sh
git -C "$g" -c user.name=t -c user.email=t@example.com commit -q -m first
gate_in_g() { # fail-pattern, args...
  FAKE_LOG="$work/log"; : > "$FAKE_LOG"
  FAKE_FAIL="$1"; shift
  env PATH="$shim:$PATH" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="$FAKE_FAIL" "$g/proto/scripts/gate" "$@" > "$work/out" 2>&1
}
printf 'two\n' > "$g/tracked.txt"
gate_in_g "fmt"
rc=$?
if [ "$rc" -ne 0 ] && [ ! -s "$work/log" ] && grep -q "uncommitted" "$work/out" && grep -q "tracked.txt" "$work/out" && grep -q "allow-dirty" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a tracked file changed since the commit: the gate refuses, names the file and runs nothing (#763)"; else bad "dirty tree rc=$rc: $(cat "$work/out") log: $(cat "$work/log")"; fi
gate_in_g "fmt" --allow-dirty
if grep -q "fmt" "$work/log" && grep -qi "working tree, not the commit" "$work/out"; then ok "--allow-dirty runs the gate anyway and says it checks the working tree, not the commit"; else bad "allow-dirty: $(cat "$work/out") log: $(cat "$work/log")"; fi
git -C "$g" checkout -q -- tracked.txt
printf 'scratch\n' > "$g/untracked.txt"
gate_in_g "fmt"
if grep -q "fmt" "$work/log" && ! grep -q "uncommitted" "$work/out"; then ok "an untracked file outside proto/, clients/ and release/ does not stop the gate"; else bad "clean tree: $(cat "$work/out") log: $(cat "$work/log")"; fi
# a new source file left out of the commit builds here and fails in CI (#785): refuse untracked, not ignored files in the source trees
rm -f "$g/untracked.txt"; mkdir -p "$g/proto/src" "$g/clients/x" "$g/release"
printf 'fn main() {}\n' > "$g/proto/src/new_mod.rs"
gate_in_g "fmt"
rc=$?
if [ "$rc" -ne 0 ] && [ ! -s "$work/log" ] && grep -q "untracked" "$work/out" && grep -q "proto/src/new_mod.rs" "$work/out" && grep -q "allow-dirty" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "an untracked file under proto/ is refused, named, and nothing runs (#785)"; else bad "untracked proto rc=$rc: $(cat "$work/out") log: $(cat "$work/log")"; fi
gate_in_g "fmt" --allow-dirty
if grep -q "fmt" "$work/log"; then ok "--allow-dirty runs the gate despite an untracked source file"; else bad "allow-dirty untracked: $(cat "$work/out")"; fi
rm -f "$g/proto/src/new_mod.rs"
for d in clients/x release; do
  printf 'x\n' > "$g/$d/new.txt"
  gate_in_g "fmt"
  if [ ! -s "$work/log" ] && grep -q "$d/new.txt" "$work/out"; then ok "an untracked file under $d is refused too (#785)"; else bad "untracked $d: $(cat "$work/out")"; fi
  rm -f "$g/$d/new.txt"
done
printf 'ignored\n' > "$g/proto/ignored.log"; printf '*.log\n' > "$g/.gitignore"; git -C "$g" add .gitignore; git -C "$g" -c user.name=t -c user.email=t@example.com commit -q -m ignore
gate_in_g "fmt"
if grep -q "fmt" "$work/log" && ! grep -q "untracked" "$work/out"; then ok "an ignored file under proto/ does not stop the gate"; else bad "ignored: $(cat "$work/out")"; fi
printf 'staged\n' > "$g/tracked.txt"; git -C "$g" add tracked.txt
gate_in_g "fmt"
if [ ! -s "$work/log" ] && grep -q "uncommitted" "$work/out"; then ok "a staged but uncommitted change is refused too"; else bad "staged: $(cat "$work/out") log: $(cat "$work/log")"; fi
git -C "$g" reset -q --hard
t0="$work/not-a-repo"; copy_gate "$t0/proto/scripts"
FAKE_LOG="$work/log"; : > "$FAKE_LOG"
if env PATH="$shim:$PATH" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="fmt" GIT_CEILING_DIRECTORIES="$work" "$t0/proto/scripts/gate" > "$work/out" 2>&1; [ -s "$work/log" ] && ! grep -q "uncommitted" "$work/out"; then ok "outside a git checkout (an export) the gate has no commit to compare and runs"; else bad "not a repo: $(cat "$work/out")"; fi

# ---- step 11 says which check failed (#1081): in an export with stub checks, the first fails with long output
d="$work/diag"; mkdir -p "$d/release"; copy_gate "$d/proto/scripts"
printf '#!/bin/sh\nexit 0\n' > "$d/proto/scripts/shuttle"
printf '#!/bin/sh\necho TIMEOUTS-OUT\nexit 0\n' > "$d/release/check-timeouts.sh"
cat > "$d/release/check-versions.sh" <<'SH'
#!/bin/sh
echo EARLY-LINE-GONE
i=0; while [ $i -lt 60 ]; do echo "versions line $i"; i=$((i+1)); done
echo STDERR-LINE >&2
exit 3
SH
printf '#!/bin/sh\necho SHOULD-NOT-RUN >> "%s/ran"\nexit 0\n' "$work" > "$d/release/test-check-versions.sh"
# the gate takes the release checks from release/cheap-checks.list through the shared runner (#2185)
cp "$here/../../release/run-cheap-checks.sh" "$d/release/run-cheap-checks.sh"
cp "$here/../../release/run-test-clock.sh" "$here/../../release/test-clock.list" "$d/release/"
printf 'release/check-timeouts.sh\nrelease/check-versions.sh\nrelease/test-check-versions.sh\n' > "$d/release/cheap-checks.list"
chmod +x "$d/proto/scripts/shuttle" "$d"/release/*.sh
rm -f "$work/ran" "$work/gate.log"
FAKE_LOG="$work/log"; : > "$FAKE_LOG"
env PATH="$shim:$PATH" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="" GIT_CEILING_DIRECTORIES="$work" GATE_LOG="$work/gate.log" "$d/proto/scripts/gate" > "$work/out" 2>&1
rc=$?
if [ "$rc" -ne 0 ] && grep -q "FAILED at step 11: release and shell checks" "$work/out" && ! grep -q "GATE PASSED" "$work/out"; then ok "a failing check in step 11 still fails the gate at step 11 (#1081)"; else bad "step 11 rc=$rc: $(tail -n 20 "$work/out")"; fi
if grep -q "release/check-versions.sh" "$work/out" && grep -q "STDERR-LINE" "$work/out" && grep -q "versions line 59" "$work/out" && ! grep -q "versions line 19" "$work/out"; then ok "the failing check's command line and its last 40 lines (stdout and stderr) are printed (#1081)"; else bad "diagnostics: $(tail -n 60 "$work/out")"; fi
if ! grep -q "TIMEOUTS-OUT" "$work/out" && [ ! -e "$work/ran" ]; then ok "a passing check stays quiet and the first failure stops the chain (#1081)"; else bad "quiet/order: $(cat "$work/out")"; fi
if grep -q "^### release/check-timeouts.sh" "$work/gate.log" && grep -q "TIMEOUTS-OUT" "$work/gate.log" && grep -q "versions line 0\$" "$work/gate.log" && grep -q "STDERR-LINE" "$work/gate.log"; then ok "GATE_LOG gets every check's command line and full output (#1081)"; else bad "GATE_LOG: $(cat "$work/gate.log" 2>&1)"; fi
rm -f "$work/gate.log"
env -u GATE_LOG PATH="$shim:$PATH" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="" GIT_CEILING_DIRECTORIES="$work" "$d/proto/scripts/gate" > "$work/out" 2>&1
if [ ! -e "$work/gate.log" ] && ! grep -q "TIMEOUTS-OUT" "$work/out"; then ok "without GATE_LOG nothing extra is written (#1081)"; else bad "no GATE_LOG: $(cat "$work/out")"; fi

# ---- the per-check watchdog (#2169): a stalled script test is killed and fails the gate, naming it, instead of stalling it
# a fake slow script test: it starts a child and waits for it for 271 s; the limit is 2 s
w="$work/slow"; mkdir -p "$w/release"; copy_gate "$w/proto/scripts"
printf '#!/bin/sh\nexit 0\n' > "$w/proto/scripts/shuttle"
printf '#!/bin/sh\necho SLOW-START\n/bin/sleep 271 &\nwait\n' > "$w/release/check-timeouts.sh"
printf '#!/bin/sh\necho SHOULD-NOT-RUN >> "%s/ran-slow"\nexit 0\n' "$work" > "$w/release/check-versions.sh"
cp "$here/../../release/run-cheap-checks.sh" "$w/release/run-cheap-checks.sh"
cp "$here/../../release/run-test-clock.sh" "$here/../../release/test-clock.list" "$w/release/"
printf '#!/bin/sh\nexit 0\n' > "$w/release/check-pair.sh"
printf 'release/check-timeouts.sh\nrelease/check-pair.sh\nrelease/check-versions.sh\n' > "$w/release/cheap-checks.list"
chmod +x "$w/proto/scripts/shuttle" "$w"/release/*.sh
rm -f "$work/ran-slow"
FAKE_LOG="$work/log"; : > "$FAKE_LOG"
t0=$SECONDS
env PATH="$shim:$PATH" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="" GIT_CEILING_DIRECTORIES="$work" GATE_CHECK_TIMEOUT_SECS=2 "$w/proto/scripts/gate" > "$work/out" 2>&1
rc=$?; took=$((SECONDS - t0))
if [ "$rc" -ne 0 ] && grep -q "FAILED at step 11: release and shell checks" "$work/out" && ! grep -q "GATE PASSED" "$work/out" && [ "$took" -lt 60 ]; then ok "a check that outlives GATE_CHECK_TIMEOUT_SECS fails the gate at its step, in seconds, not after the stall (#2169)"; else bad "watchdog rc=$rc took=${took}s: $(tail -n 20 "$work/out")"; fi
if grep -q "check TIMED OUT after 2 s" "$work/out" && grep -q "release/check-timeouts.sh" "$work/out" && grep -q "SLOW-START" "$work/out"; then ok "the timeout names the check and shows its output so far (#2169)"; else bad "timeout message: $(cat "$work/out")"; fi
if [ ! -e "$work/ran-slow" ]; then ok "the check after a timed out one does not run (the gate stops at the first failure)"; else bad "gate went on after a timeout"; fi
if ! pgrep -f '/bin/sleep 271' > /dev/null 2>&1; then ok "the timed out check's whole process tree is killed (no orphaned child)"; else bad "orphaned sleep 271 (the tree kill missed a child)"; fi
: > "$FAKE_LOG"
env PATH="$shim:$PATH" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="" GIT_CEILING_DIRECTORIES="$work" GATE_CHECK_TIMEOUT_SECS=soon "$w/proto/scripts/gate" > "$work/out" 2>&1
rc=$?
if [ "$rc" -eq 2 ] && grep -q "GATE_CHECK_TIMEOUT_SECS must be a whole number" "$work/out" && [ ! -s "$FAKE_LOG" ]; then ok "a GATE_CHECK_TIMEOUT_SECS that is not a number is refused before anything runs (#2169)"; else bad "bad timeout value rc=$rc: $(cat "$work/out")"; fi

# ---- a missing or empty cheap checks list fails the gate step instead of running nothing (#2889)
for kind in missing empty; do
  v="$work/vac-$kind"; mkdir -p "$v/release"; copy_gate "$v/proto/scripts"
  printf '#!/bin/sh\nexit 0\n' > "$v/proto/scripts/shuttle"
  cp "$here/../../release/run-test-clock.sh" "$here/../../release/test-clock.list" "$v/release/"
  # a runner that prints nothing and exits 0, like the old one on an empty list; the missing case lets the real one fail
  want="printed no checks"; [ "$kind" = missing ] && want="--list failed"
  if [ "$kind" = empty ]; then printf '#!/bin/sh\nexit 0\n' > "$v/release/run-cheap-checks.sh"; else printf '#!/bin/sh\necho "no such list" >&2\nexit 2\n' > "$v/release/run-cheap-checks.sh"; fi
  chmod +x "$v/proto/scripts/shuttle" "$v"/release/*.sh
  FAKE_LOG="$work/log"; : > "$FAKE_LOG"
  env PATH="$shim:$PATH" FAKE_LOG="$FAKE_LOG" FAKE_FAIL="" GIT_CEILING_DIRECTORIES="$work" "$v/proto/scripts/gate" > "$work/out" 2>&1
  rc=$?
  if [ "$rc" -ne 0 ] && grep -q "FAILED at step 11: release and shell checks" "$work/out" && ! grep -q "GATE PASSED" "$work/out" && grep -qF -- "$want" "$work/out"; then ok "a $kind cheap checks list fails step 11 (#2889)"; else bad "$kind list rc=$rc: $(tail -n 20 "$work/out")"; fi
done

# ---- the pre-push hook installer, in a throwaway repository -------------------------------------------------------
t="$work/repo"; copy_gate "$t/proto/scripts"; git -C "$t" init -q
cp "$here/install-git-hook" "$t/proto/scripts/"
hook="$t/.git/hooks/pre-push"
if "$t/proto/scripts/install-git-hook" > "$work/out" 2>&1 && [ -x "$hook" ] && grep -q "klatch gate" "$hook"; then ok "the installer writes an executable pre-push hook"; else bad "install: $(cat "$work/out")"; fi
before=$(cat "$hook")
if "$t/proto/scripts/install-git-hook" > "$work/out" 2>&1 && [ "$(cat "$hook")" = "$before" ]; then ok "installing twice changes nothing"; else bad "second install"; fi
"$t/proto/scripts/install-git-hook" --uninstall > "$work/out" 2>&1
if [ ! -e "$hook" ]; then ok "--uninstall removes the hook it wrote"; else bad "uninstall left the hook"; fi
printf '#!/bin/sh\necho mine\n' > "$hook"; chmod +x "$hook"
if "$t/proto/scripts/install-git-hook" > "$work/out" 2>&1; then bad "overwrote a hook it did not write"; elif grep -q "mine" "$hook" && grep -qi "already" "$work/out"; then ok "it refuses to overwrite a hook it did not write, and says so"; else bad "foreign hook: $(cat "$work/out")"; fi
"$t/proto/scripts/install-git-hook" --uninstall > "$work/out" 2>&1
if grep -q "mine" "$hook"; then ok "--uninstall leaves a hook it did not write"; else bad "uninstall removed a foreign hook"; fi

# pr-ledger: every PR gets exactly one stage and a next step (classification only, no network)
ledger="$here/pr-ledger"
stage_of() { printf '%s' "$1" | python3 -I "$ledger" --classify | cut -f1; }
expect_stage() { # json, expected, label
  got=$(stage_of "$1" 2>&1)
  if [ "$got" = "$2" ]; then ok "pr-ledger: $3"; else bad "pr-ledger: $3 (got '$got', wanted '$2')"; fi
}
G='{"name":"t","conclusion":"success"}'
expect_stage '{"checks":['"$G"'],"mergeable_state":"clean"}' ready "green and clean is ready to merge"
expect_stage '{"checks":['"$G"',{"name":"m","conclusion":null}]}' checks-running "an unfinished check is running"
expect_stage '{"checks":[{"name":"m","conclusion":null}],"idle_hours":9}' checks-running "a long-running check is still running (flagged stuck in the next step)"
expect_stage '{"checks":['"$G"',{"name":"m","conclusion":"cancelled"}]}' checks-cancelled "a cancelled job is not a failure"
expect_stage '{"checks":['"$G"',{"name":"m","conclusion":"failure"}]}' checks-red "a failed job is red"
expect_stage '{"checks":['"$G"',{"name":"m","conclusion":"failure"},{"name":"n","conclusion":"cancelled"}]}' checks-red "red wins over cancelled"
expect_stage '{"checks":['"$G"'],"mergeable_state":"dirty"}' conflict "a conflict needs an integrate"
expect_stage '{"checks":['"$G"'],"mergeable_state":"behind"}' behind "behind main needs an integrate"
expect_stage '{"checks":[]}' no-checks "no checks reported is flagged"
expect_stage '{"draft":true,"checks":['"$G"']}' draft "a draft is a draft"
expect_stage '{"merged":true,"ticket_state":"open"}' merged-open-ticket "merged with its ticket still open is not finished"
expect_stage '{"merged":true,"ticket_state":"closed"}' 'done' "merged and ticket closed is done"
expect_stage '{"merged":true,"ticket_state":"none"}' 'done' "merged with no linked ticket is done"
expect_stage '{"closed":true,"merged":false}' abandoned "closed without merging is abandoned"
expect_stage '{"same_repo":false,"checks":['"$G"'],"mergeable_state":"clean"}' fork "a green PR from another repository is not ready (#2403)"
expect_stage '{"same_repo":false,"checks":[],"mergeable_state":"dirty"}' fork "a conflicted PR from another repository is not a conflict to integrate (#2403)"
expect_stage '{"same_repo":true,"checks":['"$G"'],"mergeable_state":"clean"}' ready "a PR of this repository is classified as before"
if printf '{"idle_hours":9,"checks":[{"name":"m","conclusion":null}]}' | python3 -I "$ledger" --classify | cut -f2 | grep stuck > /dev/null; then ok "pr-ledger: a long-running check says it may be stuck"; else bad "pr-ledger: stuck hint missing"; fi

named=$(python3 -I -c "
import importlib.machinery, importlib.util, sys
l = importlib.machinery.SourceFileLoader('pl', sys.argv[1]); sp = importlib.util.spec_from_loader('pl', l)
m = importlib.util.module_from_spec(sp); l.exec_module(m)
print(*m.failing([{'name': 'a', 'conclusion': 'success'}, {'name': 'mac', 'conclusion': 'failure', 'url': 'u1'}, {'name': 'b', 'conclusion': 'cancelled', 'url': 'u2'}]), sep=';')
" "$ledger")
if [ "$named" = "mac (failure) u1;b (cancelled) u2" ]; then ok "pr-ledger: names each red or cancelled job with its link"; else bad "pr-ledger: failing jobs listed as '$named'"; fi

# pr-ledger bench stage: a merged PR is done only when benched (or when no bench ledger is in use)
expect_stage '{"merged":true,"ticket_state":"closed","benched":false}' merged-not-benched "merged but not benched is not done"
expect_stage '{"merged":true,"ticket_state":"closed","benched":true}' 'done' "merged and benched is done"
expect_stage '{"merged":true,"ticket_state":"open","benched":true}' merged-open-ticket "benched but the ticket is open still needs the close"
expect_stage '{"merged":true,"ticket_state":"none","benched":false}' merged-not-benched "no ticket and not benched still needs the bench"
if printf '{"merged":true,"benched":false}' | python3 -I "$ledger" --classify | cut -f2 | grep "run the bench" > /dev/null; then ok "pr-ledger: merged-not-benched says to run the bench"; else bad "pr-ledger: bench next action"; fi

# the pure helpers: first error line, the post text, change detection, the bench ledger file
plpy() { python3 -I -c "
import importlib.machinery, importlib.util, sys, json
l = importlib.machinery.SourceFileLoader('pl', sys.argv[1]); sp = importlib.util.spec_from_loader('pl', l)
m = importlib.util.module_from_spec(sp); l.exec_module(m)
$1
" "$ledger" "${@:2}"; }
got=$(plpy "print(m.first_error_line('Run cargo test\n\n\`\`\`\ntest a ... ok\nerror[E0425]: cannot find value x\n  --> src/lib.rs:3\n\`\`\`'))")
if [ "$got" = "error[E0425]: cannot find value x" ]; then ok "pr-ledger: first error line picks the error, not the preamble"; else bad "pr-ledger: first error line '$got'"; fi
got=$(plpy "print(repr(m.first_error_line('')), repr(m.first_error_line(None)), m.first_error_line('only this line'))")
if [ "$got" = "'' '' only this line" ]; then ok "pr-ledger: no summary gives nothing, and a plain summary falls back to its first line"; else bad "pr-ledger: error fallback '$got'"; fi
got=$(plpy "print(*m.failing([{'name': 'mac', 'conclusion': 'failure', 'url': 'u1', 'error': 'boom'}]), sep=';')")
if [ "$got" = "mac (failure) u1: boom" ]; then ok "pr-ledger: a failing job shows its first error line"; else bad "pr-ledger: failing with error '$got'"; fi
got=$(plpy "
rows = [({'number': 7, 'ticket': 5}, 'checks-red', 'fix it'), ({'number': 3, 'ticket': None}, 'ready', 'merge')]
print(m.post_text(rows).replace(chr(10), '|'))")
if [ "$got" = "PRs needing a step:|#3 ready (no ticket): merge|#7 checks-red (#5): fix it" ]; then ok "pr-ledger: the post text lists PRs sorted by number"; else bad "pr-ledger: post text '$got'"; fi
got=$(plpy "print(repr(m.post_text([])))")
if [ "$got" = "None" ]; then ok "pr-ledger: nothing needing a step posts nothing"; else bad "pr-ledger: empty post text '$got'"; fi
sf="$work/post-state"
got=$(plpy "
a = m.changed_since_last('x', sys.argv[2]); b = m.changed_since_last('x', sys.argv[2])
m.remember_post('x', sys.argv[2])
print(a, b, m.changed_since_last('x', sys.argv[2]), m.changed_since_last('y', sys.argv[2]), open(sys.argv[2]).read())" "$sf")
if [ "$got" = "True True False True x" ]; then ok "pr-ledger: asking whether the text changed records nothing; only remember_post does (#2405)"; else bad "pr-ledger: change detection '$got'"; fi
bl="$work/bench.json"
got=$(plpy "
print(m.is_benched(sys.argv[2], 5))
m.record_bench(sys.argv[2], 5); m.record_bench(sys.argv[2], 5); m.record_bench(sys.argv[2], 9)
print(m.is_benched(sys.argv[2], 5), m.is_benched(sys.argv[2], 6), sorted(json.load(open(sys.argv[2]))['benched']))" "$bl")
if [ "$got" = "False
True False [5, 9]" ]; then ok "pr-ledger: the bench ledger records PRs once and answers is-benched"; else bad "pr-ledger: bench ledger '$got'"; fi

# pr-ledger ticket links: only Closes/Fixes/Resolves closes; Refs links without closing; a bare (#N) is nothing (#758)
link_of() { python3 -I -c "
import importlib.machinery, importlib.util, sys
l = importlib.machinery.SourceFileLoader('pl', sys.argv[1]); sp = importlib.util.spec_from_loader('pl', l)
m = importlib.util.module_from_spec(sp); l.exec_module(m)
print(*m.ticket_of({'title': sys.argv[2], 'body': sys.argv[3]}))
" "$ledger" "$1" "$2"; }
expect_link() { # title, body, expected, label
  got=$(link_of "$1" "$2")
  if [ "$got" = "$3" ]; then ok "pr-ledger: $4"; else bad "pr-ledger: $4 (got '$got', wanted '$3')"; fi
}
expect_link "t" "Closes #12" "12 True" "Closes links and closes"
expect_link "t" "fixes #7" "7 True" "Fixes links and closes"
expect_link "t" $'Refs #678\nfound (#733) while here' "678 False" "Refs links without closing and a bare (#N) in prose is not a link"
expect_link "t (#9)" "no keywords" "None False" "a (#N) in the title alone is not a link"
expect_link "t" $'Part of #5\nCloses #6' "6 True" "Closes wins over Part of"

# pr-ledger call savings and failure words (#754, #756): the pull is fetched only for a PR whose checks are all green, and
# a rate limit is told from other failures by its words
got=$(plpy "
g = {'conclusion': 'success'}
print(m.needs_mergeable_state([]), m.needs_mergeable_state([g]), m.needs_mergeable_state([g, {'conclusion': None}]),
      m.needs_mergeable_state([g, {'conclusion': 'failure'}]), m.needs_mergeable_state([g, {'conclusion': 'cancelled'}]),
      m.needs_mergeable_state([g, {'conclusion': 'skipped'}]))")
if [ "$got" = "True True False False False True" ]; then ok "pr-ledger: the pull is wanted when there are no checks (a conflict starts none) or every check has finished and none is bad"; else bad "pr-ledger: needs_mergeable_state '$got'"; fi
got=$(plpy "print(m.rate_limited('gh: API rate limit exceeded for user ID 1. (HTTP 403)'), m.rate_limited('read tcp: operation timed out'), m.rate_limited(None), m.rate_limited('You have exceeded a secondary rate limit'))")
if [ "$got" = "True False False True" ]; then ok "pr-ledger: a rate limit is told from a network failure by its words"; else bad "pr-ledger: rate_limited '$got'"; fi

# the mutants runner refuses a TMPDIR over 47 bytes (#778, #683, #2296): the runner gives each module $TMPDIR/klm.XXXXXX (11 more
# bytes) and the golden_consent_hooks tests pass at a 58 byte TMPDIR and fail at 60 (measured 2026-12-06), so a longer one
# fails the baseline and the run would report zero mutants. The refusal comes before anything is copied or built.
mutants="$here/mutants"
long_tmp="$work/$(printf 'd%.0s' $(seq 1 70))"
if env TMPDIR="$long_tmp" HOME="$work" PATH="/usr/bin:/bin" "$mutants" gateway-policy > "$work/out" 2>&1; then bad "mutants accepted a TMPDIR of ${#long_tmp} bytes"; else
  if grep -q "TMPDIR is ${#long_tmp} bytes" "$work/out" && grep -q "limit is 47" "$work/out"; then ok "mutants refuses a TMPDIR over 47 bytes and says why"; else bad "mutants refusal text: $(cat "$work/out")"; fi
fi
over_tmp="/tmp/$(printf 'd%.0s' $(seq 1 43))"   # 48 bytes: the default macOS TMPDIR is 49 and was the failing case
if [ "${#over_tmp}" -ne 48 ]; then bad "test setup: over_tmp is ${#over_tmp} bytes"; fi
if env TMPDIR="$over_tmp" HOME="$work" PATH="/usr/bin:/bin" "$mutants" gateway-policy > "$work/out" 2>&1; then bad "mutants accepted a TMPDIR of 48 bytes"; else
  if grep -q "TMPDIR is 48 bytes" "$work/out"; then ok "mutants refuses a TMPDIR of 48 bytes (the suffix makes it 59 for the tests)"; else bad "mutants 48 byte text: $(cat "$work/out")"; fi
fi
short_tmp="/tmp/$(printf 'd%.0s' $(seq 1 42))"   # exactly 47 bytes
if [ "${#short_tmp}" -ne 47 ]; then bad "test setup: short_tmp is ${#short_tmp} bytes"; fi
mkdir -p "$short_tmp"   # a real directory, or the not-a-directory refusal (#2641) would answer first
env TMPDIR="$short_tmp" HOME="$work" PATH="/usr/bin:/bin" "$mutants" gateway-policy > "$work/out" 2>&1
if ! grep -q "TMPDIR is" "$work/out"; then ok "mutants accepts a TMPDIR of exactly 47 bytes (it goes on to the next check)"; else bad "mutants refused 47 bytes: $(cat "$work/out")"; fi
rmdir "$short_tmp"
# a short TMPDIR that does not exist, or is a file, is refused in one line instead of a df and shell syntax error (#2641)
bad_file="$(mktemp /tmp/klt.XXXXXX)"   # short, or the length refusal (#2305) would answer first under the default macOS TMPDIR
for bad_tmp in "/tmp/klt-nodir-$$" "$bad_file"; do
  if env TMPDIR="$bad_tmp" HOME="$work" PATH="/usr/bin:/bin" "$mutants" gateway-policy > "$work/out2" 2>&1; then bad "mutants accepted TMPDIR=$bad_tmp"; else
    if grep -q "TMPDIR $bad_tmp is not a directory" "$work/out2" && ! grep -q "syntax error\|unbound" "$work/out2" && [ "$(wc -l < "$work/out2" | tr -d ' ')" = 1 ]; then ok "mutants refuses a TMPDIR that is not a directory in one line"; else bad "mutants not-a-directory text: $(cat "$work/out2")"; fi
  fi
done

rm -f "$bad_file"

# the mutants runner refuses to start on a nearly full disk (#683) and gives each module a private short TMPDIR that it
# removes afterwards (a shim cargo-mutants records the TMPDIR it was started with)
# a short TMPDIR, so the TMPDIR length check (#2305) does not refuse first under the default macOS TMPDIR (#2466)
disk_tmp="$(mktemp -d /tmp/klt.XXXXXX)"   # a real directory under 47 bytes: the runner runs df on it
if env TMPDIR="$disk_tmp" HOME="$work" PATH="/usr/bin:/bin" MUTANTS_MIN_FREE_GB=999999999 "$mutants" gateway-policy > "$work/out" 2>&1; then bad "mutants started with too little free disk"; else
  if grep -q "GB free" "$work/out" && grep -q "MUTANTS_MIN_FREE_GB" "$work/out"; then ok "mutants refuses to start when the disk is below the free space limit and says why"; else bad "mutants disk refusal text: $(cat "$work/out")"; fi
fi
rmdir "$disk_tmp"
mshim="$work/mshim"; mkdir -p "$mshim"
cat > "$mshim/cargo-mutants" <<'SH'
#!/bin/sh
echo "$TMPDIR" > "$MSHIM_LOG"
exit 0
SH
chmod +x "$mshim/cargo-mutants"
cp "$mshim/cargo-mutants" "$mshim/cargo"
# the runner asks rustc for the host to put tests under mem-guard (#3457); PATH here has no toolchain
cat > "$mshim/rustc" <<'SH'
#!/bin/sh
echo "host: x86_64-unknown-linux-gnu"
SH
chmod +x "$mshim/rustc"
short="$(mktemp -d /tmp/klt.XXXXXX)"
env HOME="$work" PATH="$mshim:/usr/bin:/bin" TMPDIR="$short" MSHIM_LOG="$work/mlog" MUTANTS_MIN_FREE_GB=0 MUTANTS_DIR="$work/mdir" "$mutants" gateway-policy > "$work/out" 2>&1
seen="$(cat "$work/mlog" 2> /dev/null)"
case "$seen" in
  "$short/klm."*) if [ -e "$seen" ]; then bad "mutants left its private TMPDIR behind: $seen"; else ok "mutants runs each module in a private short TMPDIR and removes it afterwards"; fi ;;
  *) bad "mutants did not set a private TMPDIR (saw '$seen'): $(cat "$work/out")" ;;
esac
rm -rf "$short"

# next-schema (#1070): the next free store schema number is one past the highest on main and in open PR patches
# (the migration list ends at migrate_v34 for schema 35, so the next free number is 36)
ns="$here/next-schema"
mkdir -p "$work/ns"
printf '    migrate_v33,\n    migrate_v34,\n];\n' > "$work/ns/main.rs"
printf '+    migrate_v35,\n' > "$work/ns/pr1.patch"
printf ' context\n+    migrate_v36,\n-    migrate_v99,\n' > "$work/ns/pr2.patch"
got="$(python3 -I "$ns" --main "$work/ns/main.rs" 2>&1)"
if [ "$got" = "36" ]; then ok "next-schema: one past the highest migration on main"; else bad "next-schema: main only gave '$got'"; fi
got="$(python3 -I "$ns" --main "$work/ns/main.rs" --patch "$work/ns/pr1.patch" 2>&1)"
if [ "$got" = "37" ]; then ok "next-schema: skips a number an open PR already added"; else bad "next-schema: with one PR gave '$got'"; fi
got="$(python3 -I "$ns" --main "$work/ns/main.rs" --patch "$work/ns/pr1.patch" --patch "$work/ns/pr2.patch" 2>&1)"
if [ "$got" = "38" ]; then ok "next-schema: counts only added lines, not removed ones"; else bad "next-schema: with two PRs gave '$got'"; fi

# #3496: when a gate script changed, step 11 also runs these tests; a stub stands in for them and for gate-scope
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in --gate-scripts) echo "gate-scripts: yes (stub: the gate changed)" ;; *) echo "rust: yes (stub)" ;; esac\n' > "$work/scope-gate-yes"
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in --gate-scripts) echo "gate-scripts: no (stub: none changed)" ;; *) echo "rust: yes (stub)" ;; esac\n' > "$work/scope-gate-no"
# shellcheck disable=SC2016
printf '#!/bin/sh\necho "SCRIPT-TESTS skip=${GATE_SKIP_SCRIPT_TESTS-unset} full=${GATE_FULL-unset}" >> "$FAKE_LOG"\n[ -z "$FAKE_CHECKS_FAIL_SCRIPTS" ] || { echo "stub script test failure"; exit 1; }\n' > "$work/script-tests"
chmod +x "$work/scope-gate-yes" "$work/scope-gate-no" "$work/script-tests"
gate_tests() { # scope, in-test-scripts
  FAKE_CHECKS_FAIL_SCRIPTS="${FAKE_CHECKS_FAIL_SCRIPTS:-}" GATE_FULL=0 GATE_SCOPE_RUNNER="$1" KLATCH_IN_TEST_SCRIPTS="$2" GATE_SCRIPT_TESTS_RUNNER="$work/script-tests" run_gate ""
}
if gate_tests "$work/scope-gate-yes" "" && [ "$(grep -c '^SCRIPT-TESTS skip=unset full=unset$' "$work/log")" -eq 1 ] && grep -q "gate: scope: gate-scripts: yes" "$work/out"; then
  ok "a changed gate script makes step 11 run the script tests once, without the gate's own settings, and says so (#3496)"
else bad "script tests not run: $(tr '\n' ' ' < "$work/log") // $(tail -5 "$work/out")"; fi
if FAKE_CHECKS_FAIL_SCRIPTS=1 gate_tests "$work/scope-gate-yes" ""; then bad "the gate passed with failing script tests"
elif grep -q "FAILED at step 11: release and shell checks" "$work/out" && grep -q "stub script test failure" "$work/out"; then ok "failing script tests fail the gate at step 11 (#3496)"
else bad "script test failure: $(tail -8 "$work/out")"; fi
if gate_tests "$work/scope-gate-no" "" && ! grep -q "^SCRIPT-TESTS" "$work/log"; then ok "no gate script changed: the script tests are not run (#3496)"
else bad "ran without a change: $(tr '\n' ' ' < "$work/log")"; fi
if gate_tests "$work/scope-gate-yes" 1 && ! grep -q "^SCRIPT-TESTS" "$work/log" && grep -q "already running inside test-scripts" "$work/out"; then ok "a gate started by the script tests does not start them again (#3496)"
else bad "recursion: $(tr '\n' ' ' < "$work/log") // $(grep gate-scripts "$work/out")"; fi

echo
if [ "$fails" -eq 0 ]; then echo "all gate script tests passed"; else echo "$fails gate script test(s) failed"; exit 1; fi
