#!/usr/bin/env bash
# Tests for proto/scripts/lowload.sh (#2629): the helper the gate and test-scripts.sh source so a build or a test run does not
# use the whole machine. Each case runs in a child bash so the helper's environment and traps stay out of this script.
# Nothing here builds, touches a real lock, a real home or the network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
lib="$here/lowload.sh"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-lowload-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }

# sub <script text>: run it in a clean child bash that has sourced the helper; the environment is whatever the caller set
sub() { env -u KLATCH_FULL_SPEED -u CARGO_BUILD_JOBS KLATCH_HEAVY_LOCK_DIR="$work/lock.d" bash -c 'source "$1"; shift; eval "$1"' _ "$lib" "$1"; }

# --- part 1: nice, jobs, test threads, off switch ---
base_nice="$(ps -o nice= -p $$ | tr -d ' ')"
got="$(sub 'lowload_apply; ps -o nice= -p $$ | tr -d " "')"
if [ "$got" -eq $((base_nice + 10)) ] 2>/dev/null; then ok "lowload_apply raises this shell's nice value by 10 (a child reads it back: $got)"; else bad "nice: base=$base_nice got=[$got]"; fi
got="$(sub 'lowload_apply; lowload_run sh -c "ps -o nice= -p \$\$ | tr -d \" \""')"
if [ "$got" -ge $((base_nice + 10)) ] 2>/dev/null; then ok "a command started with lowload_run runs at nice $got"; else bad "lowload_run nice: [$got]"; fi

for cores in 4 12 24 64; do
  case "$cores" in 4) want=2 ;; 12) want=4 ;; 24) want=6 ;; 64) want=6 ;; esac
  got="$(KLATCH_LOWLOAD_CORES=$cores sub 'lowload_apply; echo "$CARGO_BUILD_JOBS"')"
  if [ "$got" = "$want" ]; then ok "CARGO_BUILD_JOBS defaults to $want on $cores cores"; else bad "jobs on $cores cores: [$got], want $want"; fi
done
got="$(KLATCH_LOWLOAD_CORES=12 sub 'lowload_apply; echo "$LOWLOAD_TEST_THREADS"')"
if [ "$got" = "6" ]; then ok "the test thread cap is half the cores (6 of 12)"; else bad "threads: [$got]"; fi
got="$(KLATCH_LOWLOAD_CORES=2 sub 'lowload_apply; echo "$LOWLOAD_TEST_THREADS"')"
if [ "$got" = "2" ]; then ok "the test thread cap is at least 2"; else bad "threads min: [$got]"; fi
got="$(CARGO_BUILD_JOBS=9 KLATCH_LOWLOAD_CORES=12 bash -c 'source "$1"; lowload_apply; echo "$CARGO_BUILD_JOBS"' _ "$lib")"
if [ "$got" = "9" ]; then ok "a CARGO_BUILD_JOBS you set is kept"; else bad "jobs override: [$got]"; fi
got="$(KLATCH_LOWLOAD_CORES=12 KLATCH_TEST_THREADS=3 sub 'lowload_apply; echo "$LOWLOAD_TEST_THREADS"')"
if [ "$got" = "3" ]; then ok "KLATCH_TEST_THREADS overrides the test thread cap"; else bad "threads override: [$got]"; fi

got="$(KLATCH_FULL_SPEED=1 bash -c 'source "$1"; lowload_apply; echo "nice=$(ps -o nice= -p $$ | tr -d " ") jobs=${CARGO_BUILD_JOBS:-unset} threads=${LOWLOAD_TEST_THREADS:-unset}"' _ "$lib")"
if [ "$got" = "nice=$base_nice jobs=unset threads=unset" ]; then ok "KLATCH_FULL_SPEED=1 changes nothing: same nice, no jobs cap, no thread cap"; else bad "full speed: [$got] (base nice $base_nice)"; fi
got="$(KLATCH_FULL_SPEED=1 bash -c 'source "$1"; lowload_run sh -c "ps -o nice= -p \$\$ | tr -d \" \""' _ "$lib")"
if [ "$got" = "$base_nice" ]; then ok "KLATCH_FULL_SPEED=1 makes lowload_run run the command as it is"; else bad "full speed run: [$got]"; fi

# CI runs cargo directly, never the gate or this helper
if ! grep -rEq 'lowload|scripts/gate' "$here/../../.github/workflows"; then ok "no CI workflow uses the helper or the gate, so CI is unchanged"; else bad "a workflow references lowload or the gate"; fi

echo
if [ "$fails" -eq 0 ]; then echo "all lowload tests passed"; else echo "$fails lowload test(s) failed"; exit 1; fi
