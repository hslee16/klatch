#!/usr/bin/env bash
# Keeping the machine usable (#2629). Source this file; it defines functions and runs nothing. The gate and test-scripts.sh use it
# so that several builders gating at once do not push the load average past what the machine can take (it has reached 107 on 12
# cores). Bash 3.2 compatible (macOS). CI runs cargo directly and never sources this file.
#
#   lowload_apply        lower this shell's priority (nice +10), default CARGO_BUILD_JOBS to a third of the cores (2 to 6), and set
#                        LOWLOAD_TEST_THREADS to half the cores (at least 2) for the caller to pass to `cargo test` and nextest
#   lowload_run CMD...   run an external command at nice +10 (unless lowload_apply already did)
#
# Knobs (all optional):
#   KLATCH_FULL_SPEED=1       every function below does nothing: today's behaviour, exactly
#   CARGO_BUILD_JOBS          kept when set
#   KLATCH_TEST_THREADS       the test thread cap, instead of half the cores
#   KLATCH_LOWLOAD_CORES      pretend the machine has this many cores (tests)

# lowload_cores: the number of cores
lowload_cores() {
  local n="${KLATCH_LOWLOAD_CORES:-}"
  [ -n "$n" ] || n="$(sysctl -n hw.ncpu 2> /dev/null || nproc 2> /dev/null || getconf _NPROCESSORS_ONLN 2> /dev/null || echo 4)"
  case "$n" in '' | *[!0-9]* | 0) n=4 ;; esac
  echo "$n"
}

lowload_off() { [ "${KLATCH_FULL_SPEED:-}" = 1 ]; }

# lowload_apply: see the header
lowload_apply() {
  lowload_off && return 0
  local cores cur jobs threads
  cores="$(lowload_cores)"
  if [ "${LOWLOAD_NICED:-}" != 1 ]; then
    cur="$(ps -o nice= -p $$ 2> /dev/null | tr -d ' ')"
    case "$cur" in '' | *[!0-9-]*) cur=0 ;; esac
    # absolute value, the form macOS and util-linux renice both take; children inherit it
    if [ "$cur" -lt 10 ]; then renice $((cur + 10)) -p $$ > /dev/null 2>&1 || true; fi
    export LOWLOAD_NICED=1
  fi
  if [ -z "${CARGO_BUILD_JOBS:-}" ]; then
    jobs=$((cores / 3))
    [ "$jobs" -lt 2 ] && jobs=2
    [ "$jobs" -gt 6 ] && jobs=6
    export CARGO_BUILD_JOBS="$jobs"
  fi
  threads="${KLATCH_TEST_THREADS:-}"
  case "$threads" in '' | *[!0-9]* | 0)
    threads=$((cores / 2))
    [ "$threads" -lt 2 ] && threads=2
    ;;
  esac
  LOWLOAD_TEST_THREADS="$threads"
  export LOWLOAD_TEST_THREADS
}

# lowload_run CMD...: an external command at nice +10 (a shell function cannot be started by nice: call lowload_apply instead)
lowload_run() {
  if lowload_off || [ "${LOWLOAD_NICED:-}" = 1 ]; then "$@"; else nice -n 10 "$@"; fi
}
