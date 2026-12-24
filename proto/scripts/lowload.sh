#!/usr/bin/env bash
# Keeping the machine usable (#2629). Source this file; it defines functions and runs nothing. The gate and test-scripts.sh use it
# so that several builders gating at once do not push the load average past what the machine can take (it has reached 107 on 12
# cores). Bash 3.2 compatible (macOS). CI runs cargo directly and never sources this file.
#
#   lowload_apply        lower this shell's priority (nice +10), default CARGO_BUILD_JOBS to a third of the cores (2 to 6), and set
#                        LOWLOAD_TEST_THREADS to half the cores (at least 2) for the caller to pass to `cargo test` and nextest.
#                        When the load is already low (see LOWLOAD_QUIET_DIVISOR below) the job and thread caps are lifted so a
#                        lone run is not slowed: CARGO_BUILD_JOBS is left unset and LOWLOAD_TEST_THREADS is not set. nice +10
#                        stays either way. A CARGO_BUILD_JOBS or KLATCH_TEST_THREADS set by the caller always wins.
#   lowload_run CMD...   run an external command at nice +10 (unless lowload_apply already did)
#   lowload_lock_acquire LABEL   take the machine-wide heavy-run lock, waiting for its holder up to KLATCH_HEAVY_WAIT_SECS (default
#                        3600, 60 minutes); returns 1 with a clear message when the wait runs out. Never kills the holder.
#   lowload_load_guard   before a heavy phase: wait (bounded) while the 1-minute load average is above 2 x cores, then go on
#   lowload_lock_trap [CMD]      release the lock (after running CMD) when this shell ends by exit, INT, TERM or HUP
#   lowload_lock_release         release it now (only if this shell took it)
#
# Knobs (all optional):
#   KLATCH_FULL_SPEED=1       every function below does nothing: today's behaviour, exactly
#   CARGO_BUILD_JOBS          kept when set
#   KLATCH_TEST_THREADS       the test thread cap, instead of half the cores
#   KLATCH_LOWLOAD_CORES      pretend the machine has this many cores (tests)
#   KLATCH_HEAVY_WAIT_SECS    how long to wait for the lock (default 3600)
#   KLATCH_HEAVY_POLL_SECS    how often to look at it (default 5)
#   KLATCH_LOAD_MAX           the load average above which a start waits (default 2 x cores)
#   KLATCH_LOAD_WAIT_SECS     the longest it waits (default 600; 0 turns the guard off); it then goes on and says so
#   KLATCH_LOAD_POLL_SECS     how often it looks (default 10)
#   KLATCH_SWAP_MAX           the share of swap in use (percent, default 80) at or above which the machine counts as busy: a start waits,
#                             the caps drop to 2 jobs and 2 test threads, and it is never "quiet" (#3232); 0 turns this off
#   KLATCH_MEM_FREE_MIN       free memory (percent, default 25) below which high swap use counts: both must hold (#3232 follow-up)
#   KLATCH_MEM_SOURCE         a file holding a number, read instead of the real free memory share (tests)
#   KLATCH_SWAP_SOURCE        a file holding a number, read instead of the real swap use (tests)
#   KLATCH_LOAD_SOURCE        a file holding a number, read instead of the real load average (tests)
#   KLATCH_HEAVY_LOCK_DIR     the lock directory (default /tmp/klatch-heavy-<uid>.lock.d, the same for every worktree and shell)
#
# The lock is a directory (macOS has no flock) holding `pid` (the holder) and `info` (who and since when). The holder is the shell
# that creates `pid` with noclobber (O_EXCL). mkdir's exit status is not enough: uutils mkdir 0.10 (Ubuntu 26.04) also succeeds
# when another process creates the directory while it runs (#3017). A holder that is gone (kill -0 fails) leaves a stale lock, which the next runner takes over. A child of the holder,
# such as a gate started by test-scripts.sh, sees KLATCH_HEAVY_LOCK_HOLDER and passes through instead of waiting on its parent.
# Each attempt (create, or judge stale and take over) runs under a kernel lock (flock, through perl) on the file DIR.flock, so two
# waiters can never both take over one stale lock (#3018). The kernel drops it when the process ends, so it is never stale itself;
# the file stays. Without perl the attempt runs unguarded.

# "The load is already low" (#2683): the 1-minute load average, sampled the way the load guard samples it (lowload_loadavg, so
# KLATCH_LOAD_SOURCE works), is below cores / LOWLOAD_QUIET_DIVISOR, that is below a quarter of the cores. A load that cannot be
# read is not low. This one constant is the definition; the docs quote it.
LOWLOAD_QUIET_DIVISOR=4
# The default wait for the heavy-run lock, in seconds (60 minutes; one holder at a time, #2683)
LOWLOAD_HEAVY_WAIT_DEFAULT=3600

# lowload_cores: the number of cores
lowload_cores() {
  local n="${KLATCH_LOWLOAD_CORES:-}"
  [ -n "$n" ] || n="$(sysctl -n hw.ncpu 2> /dev/null || nproc 2> /dev/null || getconf _NPROCESSORS_ONLN 2> /dev/null || echo 4)"
  case "$n" in '' | *[!0-9]* | 0) n=4 ;; esac
  echo "$n"
}

lowload_off() { [ "${KLATCH_FULL_SPEED:-}" = 1 ]; }

# lowload_swap_pct: the share of swap in use, a whole number 0 to 100; 0 when it cannot be read or there is no swap (#3232).
# macOS: `sysctl vm.swapusage`; Linux: /proc/meminfo. KLATCH_SWAP_SOURCE is a file holding a number, read instead (tests).
lowload_swap_pct() {
  local v="" total used
  if [ -n "${KLATCH_SWAP_SOURCE:-}" ]; then v="$(cat "$KLATCH_SWAP_SOURCE" 2> /dev/null)"
  elif [ -r /proc/meminfo ]; then
    v="$(awk '/^SwapTotal:/ { t = $2 } /^SwapFree:/ { f = $2 } END { if (t > 0) printf "%d", (t - f) * 100 / t }' /proc/meminfo 2> /dev/null)"
  else
    # "total = 7168.00M  used = 6144.00M  free = 1024.00M  (encrypted)"
    total="$(sysctl -n vm.swapusage 2> /dev/null | sed -n 's/.*total = \([0-9.]*\)M.*/\1/p')"
    used="$(sysctl -n vm.swapusage 2> /dev/null | sed -n 's/.*used = \([0-9.]*\)M.*/\1/p')"
    v="$(awk -v t="${total:-0}" -v u="${used:-0}" 'BEGIN { if (t > 0) printf "%d", u * 100 / t }')"
  fi
  case "$v" in '' | *[!0-9]*) v=0 ;; esac
  echo "$v"
}

# lowload_mem_free_pct: the share of memory that is free or easy to reclaim now, a whole number 0 to 100; 100 when it cannot
# be read (so an unreadable value never starves a start). macOS: `memory_pressure` ("System-wide memory free percentage");
# Linux: MemAvailable over MemTotal. KLATCH_MEM_SOURCE is a file holding a number, read instead (tests).
lowload_mem_free_pct() {
  local v=""
  if [ -n "${KLATCH_MEM_SOURCE:-}" ]; then v="$(cat "$KLATCH_MEM_SOURCE" 2> /dev/null)"
  elif [ -r /proc/meminfo ]; then
    v="$(awk '/^MemTotal:/ { t = $2 } /^MemAvailable:/ { a = $2 } END { if (t > 0) printf "%d", a * 100 / t }' /proc/meminfo 2> /dev/null)"
  else
    v="$(memory_pressure 2> /dev/null | sed -n 's/.*free percentage: *\([0-9]*\)%.*/\1/p' | head -1)"
  fi
  case "$v" in '' | *[!0-9]*) v=100 ;; esac
  echo "$v"
}

# lowload_starved: the machine is paging NOW (#3232): swap use is at or above KLATCH_SWAP_MAX percent (default 80) and free
# memory is below KLATCH_MEM_FREE_MIN percent (default 25). Swap use alone is not enough: macOS leaves pages in swap long
# after the memory pressure that put them there has gone, so a machine can sit at 90 percent swap and 60 percent free.
lowload_starved() {
  local max="${KLATCH_SWAP_MAX:-80}" min="${KLATCH_MEM_FREE_MIN:-25}"
  case "$max" in '' | *[!0-9]*) max=80 ;; esac
  case "$min" in '' | *[!0-9]*) min=25 ;; esac
  [ "$max" -gt 0 ] && [ "$(lowload_swap_pct)" -ge "$max" ] && [ "$(lowload_mem_free_pct)" -lt "$min" ]
}

# lowload_is_quiet: the load is already low (see LOWLOAD_QUIET_DIVISOR); false when it cannot be read
lowload_is_quiet() {
  local load
  lowload_starved && return 1
  load="$(lowload_loadavg)"
  awk -v l="$load" -v c="$(lowload_cores)" -v d="$LOWLOAD_QUIET_DIVISOR" 'BEGIN { exit !(l != "" && l + 0 < c / d) }'
}

# lowload_apply: see the header
lowload_apply() {
  # at full speed a cap inherited from a parent that did not run at full speed is dropped too
  if lowload_off; then unset LOWLOAD_TEST_THREADS; return 0; fi
  local cores cur jobs threads quiet=0
  lowload_is_quiet && quiet=1
  cores="$(lowload_cores)"
  if [ "${LOWLOAD_NICED:-}" != 1 ]; then
    cur="$(ps -o nice= -p $$ 2> /dev/null | tr -d ' ')"
    case "$cur" in '' | *[!0-9-]*) cur=0 ;; esac
    # absolute value, the form macOS and util-linux renice both take; children inherit it
    if [ "$cur" -lt 10 ]; then renice $((cur + 10)) -p $$ > /dev/null 2>&1 || true; fi
    export LOWLOAD_NICED=1
  fi
  if [ -z "${CARGO_BUILD_JOBS:-}" ] && [ "$quiet" -eq 0 ]; then
    jobs=$((cores / 3))
    [ "$jobs" -lt 2 ] && jobs=2
    [ "$jobs" -gt 6 ] && jobs=6
    # paging machine (#3232): the smallest cap
    lowload_starved && jobs=2
    export CARGO_BUILD_JOBS="$jobs"
  fi
  threads="${KLATCH_TEST_THREADS:-}"
  case "$threads" in '' | *[!0-9]* | 0)
    # a quiet machine: no thread cap (a cap inherited from a busier parent is dropped)
    if [ "$quiet" -eq 1 ]; then unset LOWLOAD_TEST_THREADS; return 0; fi
    threads=$((cores / 2))
    [ "$threads" -lt 2 ] && threads=2
    lowload_starved && threads=2
    ;;
  esac
  LOWLOAD_TEST_THREADS="$threads"
  export LOWLOAD_TEST_THREADS
}

# lowload_run CMD...: an external command at nice +10 (a shell function cannot be started by nice: call lowload_apply instead)
lowload_run() {
  if lowload_off || [ "${LOWLOAD_NICED:-}" = 1 ]; then "$@"; else nice -n 10 "$@"; fi
}

lowload_lock_dir() { echo "${KLATCH_HEAVY_LOCK_DIR:-/tmp/klatch-heavy-$(id -u).lock.d}"; }

# lowload_lock_owned: this shell took the lock and it is still ours
lowload_lock_owned() {
  [ "${LOWLOAD_LOCK_TAKEN:-}" = "$$" ] && [ "$(cat "$(lowload_lock_dir)/pid" 2> /dev/null)" = "$$" ]
}

# lowload_lock_describe DIR: "pid N (LABEL) since HH:MM:SS", from the files the holder wrote
lowload_lock_describe() {
  local d="$1" pid info label since
  pid="$(cat "$d/pid" 2> /dev/null)"
  info="$(cat "$d/info" 2> /dev/null)"
  label="${info#*label=}"; [ "$label" = "$info" ] && label="unknown"
  since="${info#*since=}"; since="${since%% *}"; [ "$since" = "$info" ] && since="unknown"
  echo "pid ${pid:-unknown} ($label) since $since"
}

# lowload_lock_stale DIR: the holder is gone (or the lock never got a pid and is over 10 seconds old)
lowload_lock_stale() {
  local d="$1" pid age mtime
  pid="$(cat "$d/pid" 2> /dev/null)"
  case "$pid" in
    '')
      # between mkdir and the pid write a lock is young; an old one without a pid was abandoned
      # GNU stat first: on Linux `stat -f %m DIR` is the filesystem form, exits non-zero and prints a block of text first (#2747),
      # which broke the arithmetic and kept an old pidless lock held; BSD stat (macOS) has no -c and falls through to -f
      mtime="$(stat -c %Y "$d" 2> /dev/null || stat -f %m "$d" 2> /dev/null || true)"
      case "$mtime" in '' | *[!0-9]*) mtime="$(date +%s)" ;; esac
      age=$(($(date +%s) - mtime))
      [ "$age" -gt 10 ]
      ;;
    *[!0-9]*) return 0 ;;
    *) ! kill -0 "$pid" 2> /dev/null ;;
  esac
}

# lowload_lock_try DIR LABEL: one attempt at the lock, never blocking; 0 when this shell now holds it
lowload_lock_try() {
  local d="$1" label="$2" moved
  (
    # lock_ex | lock_nb on fd 9: it belongs to the open file, so it lasts until this subshell closes the fd, not only while perl runs
    if command -v perl > /dev/null 2>&1; then perl -e 'open(F, ">>&=", 9) && flock(F, 6) or exit 1' || exit 1; fi
    # the noclobber write is the claim: only one shell can create pid, whatever mkdir said (#3017)
    claim() { mkdir "$d" 2> /dev/null && (set -C; printf '%s\n' "$$" > "$d/pid") 2> /dev/null; }
    if ! claim; then
      lowload_lock_stale "$d" || exit 1
      echo "lowload: taking over a stale heavy-run lock: $(lowload_lock_describe "$d") is gone" >&2
      # rename first, then delete the renamed copy
      moved="$d.stale.$$"
      mv "$d" "$moved" 2> /dev/null && rm -rf "$moved"
      claim || exit 1
    fi
    printf 'pid=%s since=%s epoch=%s cwd=%s label=%s\n' "$$" "$(date +%H:%M:%S)" "$(date +%s)" "$PWD" "$label" > "$d/info"
  ) 9>> "$d.flock"
}

# lowload_lock_acquire LABEL
lowload_lock_acquire() {
  lowload_off && return 0
  local label="${1:-heavy run}" d wait_s poll waited=0 said=0 began=$SECONDS
  d="$(lowload_lock_dir)"
  wait_s="${KLATCH_HEAVY_WAIT_SECS:-$LOWLOAD_HEAVY_WAIT_DEFAULT}"; poll="${KLATCH_HEAVY_POLL_SECS:-5}"
  case "$wait_s" in '' | *[!0-9]*) echo "lowload: KLATCH_HEAVY_WAIT_SECS must be a whole number of seconds" >&2; return 1 ;; esac
  # a child of the holder shares its lock
  if [ -n "${KLATCH_HEAVY_LOCK_HOLDER:-}" ] && [ "$(cat "$d/pid" 2> /dev/null)" = "$KLATCH_HEAVY_LOCK_HOLDER" ] \
    && kill -0 "$KLATCH_HEAVY_LOCK_HOLDER" 2> /dev/null; then
    return 0
  fi
  while :; do
    if lowload_lock_try "$d" "$label"; then
      LOWLOAD_LOCK_TAKEN="$$"
      KLATCH_HEAVY_LOCK_HOLDER="$$"
      export KLATCH_HEAVY_LOCK_HOLDER
      return 0
    fi
    if [ "$said" -eq 0 ]; then
      echo "lowload: waiting for the heavy-run lock held by $(lowload_lock_describe "$d"); waiting up to ${wait_s}s (KLATCH_HEAVY_WAIT_SECS), KLATCH_FULL_SPEED=1 skips it" >&2
      said=1
    fi
    if [ "$waited" -ge "$wait_s" ]; then
      echo "lowload: gave up after ${wait_s}s: the heavy-run lock is still held by $(lowload_lock_describe "$d"); nothing was killed. Wait for it, raise KLATCH_HEAVY_WAIT_SECS, or run with KLATCH_FULL_SPEED=1 to skip the lock" >&2
      return 1
    fi
    sleep "$poll"
    waited=$((SECONDS - began))
  done
}

# lowload_lock_release
lowload_lock_release() {
  if lowload_lock_owned; then rm -rf "$(lowload_lock_dir)"; LOWLOAD_LOCK_TAKEN=""; fi
  return 0
}

# lowload_lock_trap [CMD]: release on every way out; INT, TERM and HUP become an exit so the EXIT trap runs
lowload_lock_trap() {
  # shellcheck disable=SC2064
  trap "${1:+$1; }lowload_lock_release" EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  trap 'exit 129' HUP
}

# lowload_loadavg: the 1-minute load average, as a number
lowload_loadavg() {
  local v
  if [ -n "${KLATCH_LOAD_SOURCE:-}" ]; then cat "$KLATCH_LOAD_SOURCE" 2> /dev/null; return 0; fi
  if [ -r /proc/loadavg ]; then v="$(cut -d' ' -f1 /proc/loadavg)"; else v="$(uptime | sed -e 's/.*load averages*: *//' -e 's/[ ,].*//')"; fi
  echo "${v//,/.}"
}

# lowload_load_guard: wait while the machine is busy, so a heavy phase does not start on top of other work. It looks before the
# phase starts, once: a gate started by a run that already looked (LOWLOAD_GUARDED) never waits for the load its parent caused.
lowload_load_guard() {
  lowload_off && return 0
  [ "${LOWLOAD_GUARDED:-}" = 1 ] && return 0
  local wait_s="${KLATCH_LOAD_WAIT_SECS:-600}" poll="${KLATCH_LOAD_POLL_SECS:-10}" max load busy swap began=$SECONDS said=0
  case "$wait_s" in '' | *[!0-9]*) wait_s=600 ;; esac
  [ "$wait_s" -eq 0 ] && return 0
  export LOWLOAD_GUARDED=1
  max="${KLATCH_LOAD_MAX:-$((2 * $(lowload_cores)))}"
  while :; do
    load="$(lowload_loadavg)"
    # a load that cannot be read counts as quiet
    busy=0; swap="$(lowload_swap_pct)"
    awk -v l="${load:-0}" -v m="$max" 'BEGIN { exit !(l + 0 > m + 0) }' && busy=1
    # a machine that is paging is busy too, whatever its load average says (#3232)
    lowload_starved && busy=1
    [ "$busy" -eq 1 ] || return 0
    if [ "$said" -eq 0 ]; then
      echo "lowload: the 1-minute load average is $load (limit $max, KLATCH_LOAD_MAX) and swap is ${swap}% used (limit ${KLATCH_SWAP_MAX:-80}, KLATCH_SWAP_MAX); waiting up to ${wait_s}s (KLATCH_LOAD_WAIT_SECS) for it to drop before starting, KLATCH_FULL_SPEED=1 skips this" >&2
      said=1
    fi
    if [ $((SECONDS - began)) -ge "$wait_s" ]; then
      echo "lowload: the load average is $load and swap ${swap}% after ${wait_s}s; proceeding anyway, with the job and thread caps at 2 while swap is high" >&2
      return 0
    fi
    sleep "$poll"
  done
}
