#!/usr/bin/env bash
# shellcheck disable=SC2016,SC2154,SC2115
# (single-quoted scripts for child shells; pid_a and pid_t are set through eval; the fifo dir is a fresh temp dir)
# Tests for proto/scripts/lowload.sh (#2629): the helper the gate and test-scripts.sh source so a build or a test run does not
# use the whole machine. Each case runs in a child bash so the helper's environment and traps stay out of this script.
# Nothing here builds, touches a real lock, a real home or the network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
lib="$here/lowload.sh"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-lowload-test.XXXXXX")"
trap 'kill -9 "${pid_a:-0}" "${pid_t:-0}" 2> /dev/null; rm -rf "$work"' EXIT
fails=0
# The gate runs this file, so it can start inside a run that has already applied the helper (#2637): drop what that run
# exported, or the cases below see its caps, its guard marker and its lock instead of a clean start.
unset CARGO_BUILD_JOBS KLATCH_TEST_THREADS LOWLOAD_TEST_THREADS LOWLOAD_NICED LOWLOAD_GUARDED KLATCH_HEAVY_LOCK_HOLDER \
  KLATCH_FULL_SPEED KLATCH_LOWLOAD_CORES KLATCH_LOAD_MAX KLATCH_LOAD_WAIT_SECS KLATCH_HEAVY_WAIT_SECS KLATCH_HEAVY_POLL_SECS
# the machine's own swap must not change a case (#3232): swap reads 0 unless a case sets KLATCH_SWAP_SOURCE itself
echo 0 > "$work/swap0"; export KLATCH_SWAP_SOURCE="$work/swap0"
echo 10 > "$work/mem10"; echo 60 > "$work/mem60"; export KLATCH_MEM_SOURCE="$work/mem10"
unset KLATCH_SWAP_MAX KLATCH_MEM_FREE_MIN
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }

# sub <script text>: run it in a clean child bash that has sourced the helper; the environment is whatever the caller set
sub() { env -u KLATCH_FULL_SPEED -u CARGO_BUILD_JOBS KLATCH_HEAVY_LOCK_DIR="$work/lock.d" bash -c 'source "$1"; shift; eval "$1"' _ "$lib" "$1"; }

# --- part 1: nice, jobs, test threads, off switch ---
# the cap tests below run on a busy machine (load 50); part 1b covers a quiet one
echo 50 > "$work/busy"; export KLATCH_LOAD_SOURCE="$work/busy"
base_nice="$(ps -o nice= -p $$ | tr -d ' ')"
# lowload_apply raises a shell below nice 10 by 10 and leaves one already at 10 or above alone (the gate has done it)
want_nice=$((base_nice < 10 ? base_nice + 10 : base_nice))
got="$(sub 'lowload_apply; ps -o nice= -p $$ | tr -d " "')"
if [ "$got" -eq "$want_nice" ] 2>/dev/null; then ok "lowload_apply raises this shell's nice value by 10 (a child reads it back: $got)"; else bad "nice: base=$base_nice got=[$got]"; fi
got="$(sub 'lowload_apply; lowload_run sh -c "ps -o nice= -p \$\$ | tr -d \" \""')"
if [ "$got" -ge "$want_nice" ] 2>/dev/null; then ok "a command started with lowload_run runs at nice $got"; else bad "lowload_run nice: [$got]"; fi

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

# --- part 1b: caps are lifted when the load is already low (#2683) ---
echo 2 > "$work/quiet"   # on 12 cores, low means below 3 (a quarter)
got="$(KLATCH_LOAD_SOURCE="$work/quiet" KLATCH_LOWLOAD_CORES=12 sub 'lowload_apply; echo "jobs=${CARGO_BUILD_JOBS:-unset} threads=${LOWLOAD_TEST_THREADS:-unset}"')"
if [ "$got" = "jobs=unset threads=unset" ]; then ok "a quiet machine (load 2 of 12 cores): job and thread caps are lifted"; else bad "quiet caps: [$got]"; fi
got="$(KLATCH_LOAD_SOURCE="$work/quiet" sub 'lowload_apply; ps -o nice= -p $$ | tr -d " "')"
if [ "$got" -eq "$want_nice" ] 2>/dev/null; then ok "nice +10 stays when the load is low"; else bad "quiet nice: [$got]"; fi
echo 3 > "$work/edge"
got="$(KLATCH_LOAD_SOURCE="$work/edge" KLATCH_LOWLOAD_CORES=12 sub 'lowload_apply; echo "jobs=${CARGO_BUILD_JOBS:-unset} threads=${LOWLOAD_TEST_THREADS:-unset}"')"
if [ "$got" = "jobs=4 threads=6" ]; then ok "load exactly a quarter of the cores is not low: caps kept"; else bad "edge caps: [$got]"; fi
got="$(KLATCH_LOAD_SOURCE="$work/busy" KLATCH_LOWLOAD_CORES=12 sub 'lowload_apply; echo "jobs=${CARGO_BUILD_JOBS:-unset} threads=${LOWLOAD_TEST_THREADS:-unset}"')"
if [ "$got" = "jobs=4 threads=6" ]; then ok "a busy machine keeps the caps"; else bad "busy caps: [$got]"; fi
: > "$work/unreadable"
got="$(KLATCH_LOAD_SOURCE="$work/unreadable" KLATCH_LOWLOAD_CORES=12 sub 'lowload_apply; echo "jobs=${CARGO_BUILD_JOBS:-unset}"')"
if [ "$got" = "jobs=4" ]; then ok "a load that cannot be read keeps the caps"; else bad "unreadable caps: [$got]"; fi
got="$(KLATCH_LOAD_SOURCE="$work/quiet" KLATCH_LOWLOAD_CORES=12 KLATCH_TEST_THREADS=3 bash -c 'source "$1"; CARGO_BUILD_JOBS=9; lowload_apply; echo "jobs=$CARGO_BUILD_JOBS threads=${LOWLOAD_TEST_THREADS:-unset}"' _ "$lib")"
if [ "$got" = "jobs=9 threads=3" ]; then ok "an explicit CARGO_BUILD_JOBS and KLATCH_TEST_THREADS win on a quiet machine"; else bad "quiet override: [$got]"; fi
got="$(env -u KLATCH_HEAVY_WAIT_SECS bash -c 'source "$1"; echo "${LOWLOAD_HEAVY_WAIT_DEFAULT:-unset}"' _ "$lib")"
if [ "$got" = "3600" ]; then ok "the default wait for the heavy lock is 3600 s"; else bad "wait default: [$got]"; fi

# --- part 2: the cross-process heavy-run lock ---
# holder LOCKDIR NAME: a child bash that takes the lock, writes NAME.held, then waits on the fifo NAME.release (or a signal)
fifo_dir="$work/fifos"; mkdir -p "$fifo_dir"
start_holder() { # name, extra env assignments...
  local name="$1"; shift
  mkfifo "$fifo_dir/$name.release"
  env "$@" KLATCH_HEAVY_LOCK_DIR="$work/lock.d" bash -c '
    source "$1"; lowload_lock_trap
    lowload_lock_acquire "holder $2" || exit 9
    : > "$3/$2.held"
    ( read -r _ < "$3/$2.release" ) &
    r=$!
    sh "$4" "$5" "$r" 120 > /dev/null 2>&1 &
    wait "$r"
  ' _ "$lib" "$name" "$fifo_dir" "$here/../klatch/tests/common/orphan-guard.sh" "$$" > "$work/$name.out" 2>&1 &
  eval "pid_$name=$!"
  # a killed test run opens no release fifo, so the holder and its reader are guarded (#2939)
  sh "$here/../klatch/tests/common/orphan-guard.sh" $$ "$!" 120 > /dev/null 2>&1 &
  local i=0
  while [ ! -e "$fifo_dir/$name.held" ] && [ "$i" -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
}
release_holder() { printf 'go\n' > "$fifo_dir/$1.release"; }
rm -rf "$work/lock.d"
start_holder a
if [ -d "$work/lock.d" ] && [ "$(cat "$work/lock.d/pid")" = "$pid_a" ]; then ok "the holder takes the lock and records its pid"; else bad "lock not taken: $(cat "$work/a.out" 2>&1) pid=$pid_a"; fi
t0=$SECONDS
out="$(KLATCH_HEAVY_WAIT_SECS=2 KLATCH_HEAVY_POLL_SECS=0.2 sub 'lowload_lock_acquire "second"' 2>&1)"; rc=$?
if [ "$rc" -ne 0 ] && [ $((SECONDS - t0)) -le 6 ]; then ok "a second runner does not get the lock while the first holds it, and gives up after the bounded wait"; else bad "second runner rc=$rc after $((SECONDS - t0))s: $out"; fi
if grep -q "pid $pid_a" <<< "$out" && grep -Eq "since [0-9]{2}:[0-9]{2}:[0-9]{2}" <<< "$out" && grep -q "holder a" <<< "$out" && grep -q "nothing was killed" <<< "$out" && grep -q "KLATCH_FULL_SPEED=1" <<< "$out"; then ok "the failure says who holds the lock and since when, that nothing was killed, and how to skip the wait"; else bad "wait message: $out"; fi
if [ "$(grep -c 'waiting for the heavy-run lock' <<< "$out")" -eq 1 ]; then ok "the wait prints one status line, not one per poll"; else bad "status lines: $out"; fi
if kill -0 "$pid_a" 2> /dev/null; then ok "the holder was never killed by the runner that gave up"; else bad "the holder died"; fi
# a runner that waits gets the lock when the holder lets go
( KLATCH_HEAVY_WAIT_SECS=20 KLATCH_HEAVY_POLL_SECS=0.2 sub 'lowload_lock_trap; lowload_lock_acquire "waiter" && echo got-it' > "$work/waiter.out" 2>&1 ) &
waiter=$!
release_holder a
wait "$pid_a" 2> /dev/null
wait "$waiter"
if grep -q got-it "$work/waiter.out"; then ok "a waiting runner takes the lock once the holder is done"; else bad "waiter: $(cat "$work/waiter.out")"; fi
if [ ! -e "$work/lock.d" ]; then ok "the lock is gone after the holder and the waiter finish"; else bad "lock left behind: $(ls "$work/lock.d")"; fi

# a lock left by a process that is gone is taken over, and says so
mkdir -p "$work/lock.d"; sh -c 'exit 0' & dead=$!; wait "$dead"
printf '%s\n' "$dead" > "$work/lock.d/pid"; printf 'pid=%s since=01:02:03 label=old\n' "$dead" > "$work/lock.d/info"
out="$(KLATCH_HEAVY_WAIT_SECS=5 sub 'lowload_lock_acquire "taker" && cat "$KLATCH_HEAVY_LOCK_DIR/pid"' 2>&1)"
if grep -q "stale" <<< "$out" && grep -Eq "pid $dead" <<< "$out"; then ok "a lock whose holder is gone is taken over, and the takeover is reported"; else bad "stale takeover: $out"; fi
# a lock with no pid file that is older than a few seconds is stale too; a fresh one is not
rm -rf "$work/lock.d"; mkdir "$work/lock.d"; touch -t 200001010000 "$work/lock.d"
if KLATCH_HEAVY_WAIT_SECS=5 sub 'lowload_lock_acquire x' > /dev/null 2>&1; then ok "an old lock directory with no pid file is taken over"; else bad "old pidless lock not taken"; fi
# GNU stat (Linux): `stat -f %m DIR` is the filesystem form (prints text, exits 1) and only `stat -c %Y` gives the mtime. A fake
# stat on the PATH behaves that way, so the age is read right on a machine whose stat is BSD too (#2747).
mkdir -p "$work/gnubin"
cat > "$work/gnubin/stat" <<'GNU'
#!/bin/sh
[ "$1" = -c ] && { [ "$2" = %Y ] && echo 946684800 && exit 0; exit 1; }
echo "  File: \"$3\""; echo "    ID: 0 Namelen: 255 Type: ext2/ext3"; exit 1
GNU
chmod +x "$work/gnubin/stat"
rm -rf "$work/lock.d"; mkdir "$work/lock.d"
if PATH="$work/gnubin:$PATH" KLATCH_HEAVY_WAIT_SECS=5 sub 'lowload_lock_acquire x' > /dev/null 2>&1; then ok "an old pidless lock is taken over with a GNU stat"; else bad "old pidless lock not taken with a GNU stat"; fi
rm -rf "$work/lock.d"; mkdir "$work/lock.d"
if KLATCH_HEAVY_WAIT_SECS=1 KLATCH_HEAVY_POLL_SECS=0.2 sub 'lowload_lock_acquire x' > /dev/null 2>&1; then bad "a lock directory that was just made was taken over"; else ok "a lock directory that was just made, with no pid file yet, counts as held"; fi
rm -rf "$work/lock.d"

# two waiters and one stale lock (#3018): B is stopped after it judged the lock stale, A comes in, B goes on. One of them
# gets the lock, never both. B is stopped by wrapping the staleness judgement, so the interleaving does not depend on timing.
stale_lock() { rm -rf "$work/lock.d"; mkdir "$work/lock.d"; sh -c 'exit 0' & dead=$!; wait "$dead"; printf '%s\n' "$dead" > "$work/lock.d/pid"; }
# shellcheck disable=SC2016
pause_after_judging='eval "judge() $(declare -f lowload_lock_stale | sed 1d)"
  lowload_lock_stale() { judge "$@" || return 1; [ -e "$W/paused" ] && return 0; : > "$W/paused"; eval "$ON_PAUSE"; }'
stale_lock; rm -f "$work/paused" "$work/a.rc"
# shellcheck disable=SC2016
on_pause='KLATCH_HEAVY_WAIT_SECS=1 bash -c "source \"$LIB\"; lowload_lock_acquire A" > "$W/a.out" 2>&1; echo $? > "$W/a.rc"'
W="$work" LIB="$lib" ON_PAUSE="$on_pause" KLATCH_HEAVY_WAIT_SECS=1 KLATCH_HEAVY_POLL_SECS=0.2 sub "$pause_after_judging"'
lowload_lock_acquire B' > "$work/b.out" 2>&1; b_rc=$?
a_rc="$(cat "$work/a.rc" 2> /dev/null || echo none)"
if { [ "$a_rc" = 0 ] && [ "$b_rc" -ne 0 ]; } || { [ "$a_rc" = 1 ] && [ "$b_rc" -eq 0 ]; }; then ok "two waiters on one stale lock: exactly one takes it over (#3018)"; else bad "stale takeover race: a=$a_rc b=$b_rc A: $(cat "$work/a.out") B: $(cat "$work/b.out")"; fi
# a taker killed in the middle of a takeover leaves nothing that blocks the next one
stale_lock; rm -f "$work/paused"
W="$work" ON_PAUSE='sh -c "kill -9 \$PPID"' KLATCH_HEAVY_WAIT_SECS=1 sub "$pause_after_judging"'
lowload_lock_acquire killed' > /dev/null 2>&1
if [ -e "$work/paused" ] && KLATCH_HEAVY_WAIT_SECS=5 KLATCH_HEAVY_POLL_SECS=0.2 sub 'lowload_lock_acquire after' > /dev/null 2>&1; then ok "a taker killed during a takeover does not block the next one"; else bad "takeover blocked after a killed taker"; fi
rm -rf "$work/lock.d"

# the trap releases the lock on normal exit, on SIGTERM and on SIGHUP
# (SIGINT is not tested by signal: a background job starts with SIGINT ignored; the trap is the same one)
# A run under `nohup` ignores SIGHUP, and a shell cannot trap a signal that was ignored when it started, so the HUP case
# cannot pass there: it is skipped, loudly, rather than reported as a lock left behind (#3141).
hup_ignored() { [ "$(sh -c 'kill -HUP $$; echo alive' 2> /dev/null)" = alive ]; }
for how in exit TERM HUP; do
  if [ "$how" = HUP ] && hup_ignored; then ok "the HUP case is skipped: SIGHUP is ignored in this run (started under nohup?)"; continue; fi
  rm -rf "$work/lock.d" "$fifo_dir"/*; start_holder t
  if [ ! -d "$work/lock.d" ]; then bad "release on $how: holder did not take the lock"; continue; fi
  if [ "$how" = exit ]; then release_holder t; else kill -"$how" "$pid_t"; fi
  wait "$pid_t" 2> /dev/null
  [ "$how" = exit ] || release_holder t # frees the reader the holder left behind
  if [ ! -e "$work/lock.d" ]; then ok "the lock is released when the holder ends by $how"; else bad "lock left after $how"; fi
done

# a child of the holder (a nested gate) shares the lock instead of waiting on its parent
rm -rf "$work/lock.d" "$fifo_dir"/*
cat > "$work/child.sh" <<'CHILD'
source "$1"
lowload_lock_acquire child && echo child-ok
lowload_lock_release
CHILD
got="$(KLATCH_HEAVY_WAIT_SECS=2 sub 'lowload_lock_trap; lowload_lock_acquire parent && bash '"$work"'/child.sh '"$lib"'; [ -d "$KLATCH_HEAVY_LOCK_DIR" ] && echo still-held' 2>&1)"
if grep -q child-ok <<< "$got" && grep -q still-held <<< "$got"; then ok "a child process of the holder passes through, and its release leaves the parent's lock in place"; else bad "reentrancy: $got"; fi

# the off switch: no lock is taken, and a held lock is not waited on or touched
rm -rf "$work/lock.d" "$fifo_dir"/*; start_holder a
t0=$SECONDS
out="$(KLATCH_FULL_SPEED=1 KLATCH_HEAVY_WAIT_SECS=30 KLATCH_HEAVY_LOCK_DIR="$work/lock.d" bash -c 'source "$1"; lowload_lock_acquire full && echo skipped; lowload_lock_release' _ "$lib" 2>&1)"
if grep -q skipped <<< "$out" && [ $((SECONDS - t0)) -le 3 ] && [ "$(cat "$work/lock.d/pid")" = "$pid_a" ]; then ok "KLATCH_FULL_SPEED=1 skips the lock: no wait, and another runner's lock is left alone"; else bad "full speed lock: $out"; fi
release_holder a; wait "$pid_a" 2> /dev/null

# proto/scripts/heavy: a whole-lib run under the lock
rm -rf "$work/lock.d"
t0=$SECONDS
# the load guard is tested in part 3; left on, the fake busy load above would hold heavy back for its whole 600 s wait
out="$(KLATCH_LOAD_WAIT_SECS=0 KLATCH_HEAVY_LOCK_DIR="$work/lock.d" "$here/heavy" sh -c 'test -d "$KLATCH_HEAVY_LOCK_DIR" && echo locked-while-running; exit 7' 2>&1)"; rc=$?
if [ $((SECONDS - t0)) -le 30 ] && [ "$rc" -eq 7 ] && grep -q locked-while-running <<< "$out" && [ ! -e "$work/lock.d" ]; then ok "heavy runs the command under the lock, returns its exit status and releases the lock"; else bad "heavy: rc=$rc out=$out"; fi
if KLATCH_HEAVY_LOCK_DIR="$work/lock.d" "$here/heavy" > /dev/null 2>&1; then bad "heavy without a command succeeded"; else ok "heavy without a command is a usage error"; fi

# --- part 3: the load guard ---
guard() { # env assignments are the caller's; runs lowload_load_guard in a clean child
  env -u KLATCH_FULL_SPEED -u LOWLOAD_GUARDED KLATCH_LOWLOAD_CORES=4 KLATCH_LOAD_POLL_SECS=0.2 "$@" bash -c 'source "$1"; lowload_load_guard; echo "rc=$?"' _ "$lib" 2>&1
}
echo 3.5 > "$work/load"
t0=$SECONDS
out="$(guard KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=30)"
if [ $((SECONDS - t0)) -le 2 ] && [ "$out" = "rc=0" ]; then ok "a load under 2 x cores (8 on 4 cores) starts at once and prints nothing"; else bad "quiet machine: $out"; fi
echo 20 > "$work/load"
( /bin/sleep 1.5; echo 2 > "$work/load" ) & mover=$!
t0=$SECONDS
out="$(guard KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=30)"
wait "$mover"
if [ "$(grep -c 'load average' <<< "$out")" -eq 1 ] && grep -q "20" <<< "$out" && grep -q "KLATCH_LOAD_MAX" <<< "$out" && grep -q "rc=0" <<< "$out" && [ $((SECONDS - t0)) -ge 1 ] && [ $((SECONDS - t0)) -le 10 ]; then ok "a busy machine makes the start wait with one status line, then it proceeds when the load drops"; else bad "busy then quiet: $out"; fi
echo 20 > "$work/load"
t0=$SECONDS
out="$(guard KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=1)"
if grep -q "rc=0" <<< "$out" && grep -q "proceeding" <<< "$out" && [ $((SECONDS - t0)) -le 6 ]; then ok "the wait is bounded: after KLATCH_LOAD_WAIT_SECS it says so and proceeds"; else bad "bounded load wait: $out"; fi
out="$(guard KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=30 KLATCH_LOAD_MAX=25)"
if [ "$out" = "rc=0" ]; then ok "KLATCH_LOAD_MAX sets the threshold"; else bad "load max: $out"; fi
out="$(guard KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=0)"
if [ "$out" = "rc=0" ]; then ok "KLATCH_LOAD_WAIT_SECS=0 turns the guard off"; else bad "wait 0: $out"; fi
out="$(KLATCH_FULL_SPEED=1 KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=30 bash -c 'source "$1"; lowload_load_guard; echo "rc=$?"' _ "$lib" 2>&1)"
if [ "$out" = "rc=0" ]; then ok "KLATCH_FULL_SPEED=1 skips the guard"; else bad "full speed guard: $out"; fi
out="$(guard KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=30 LOWLOAD_GUARDED=1 | tail -1)"
out2="$(env -u KLATCH_FULL_SPEED KLATCH_LOWLOAD_CORES=4 LOWLOAD_GUARDED=1 KLATCH_LOAD_SOURCE="$work/load" KLATCH_LOAD_WAIT_SECS=30 bash -c 'source "$1"; lowload_load_guard; echo "rc=$?"' _ "$lib" 2>&1)"
if [ "$out2" = "rc=0" ]; then ok "a run started by a guarded run (a nested gate) does not wait for load its parent caused"; else bad "nested guard: $out2"; fi
# the real source: uptime or /proc/loadavg gives a number
got="$(bash -c 'source "$1"; lowload_loadavg' _ "$lib")"
if grep -Eq '^[0-9]+(\.[0-9]+)?$' <<< "$got"; then ok "the real load average source gives a number ($got)"; else bad "loadavg: [$got]"; fi

# CI runs cargo directly, never the gate or this helper
# The one exception is the nightly gate on main (#2747): a scheduled run, never a pull request trigger, at full speed. Any other
# workflow that names the helper or the gate still fails here.
# gate-scope (#3113) is the question "does this change touch Rust?", not the gate: CI may run it to choose its jobs
others="$(grep -rEl 'lowload|scripts/gate($|[^-])' "$here/../../.github/workflows" | grep -v '/nightly-gate\.yml$' || true)"
if [ -z "$others" ]; then ok "no CI workflow but the nightly gate uses the helper or the gate, so CI is unchanged"; else bad "a workflow other than nightly-gate.yml references lowload or the gate"; fi
if ! grep -Eq '^[[:space:]]*pull_request' "$here/../../.github/workflows/nightly-gate.yml"; then ok "the nightly gate does not run on pull requests"; else bad "nightly-gate.yml has a pull_request trigger"; fi

# --- part 9 (#3232): a machine that is paging is busy whatever its load average says ---
echo 2 > "$work/lowl"; echo 90 > "$work/swap90"; echo 79 > "$work/swap79"
got="$(KLATCH_SWAP_SOURCE="$work/swap90" sub 'lowload_swap_pct')"
if [ "$got" = 90 ]; then ok "lowload_swap_pct reads the swap use (KLATCH_SWAP_SOURCE)"; else bad "swap pct: $got"; fi
got="$(KLATCH_SWAP_SOURCE="$work/nothere" sub 'lowload_swap_pct')"
if [ "$got" = 0 ]; then ok "an unreadable swap use counts as none"; else bad "swap unreadable: $got"; fi
got="$(sub 'lowload_swap_pct' 2>&1; env -u KLATCH_SWAP_SOURCE bash -c "source $lib; lowload_swap_pct" | grep -cE '^[0-9]+$')"
if [ "$(echo "$got" | tail -1)" = 1 ]; then ok "the real swap reading is a whole number 0 to 100 on this machine"; else bad "real swap: $got"; fi
got="$(KLATCH_SWAP_SOURCE="$work/swap79" sub 'lowload_starved && echo starved || echo fine')"
if [ "$got" = fine ]; then ok "swap at 79 percent is not starved"; else bad "79: $got"; fi
got="$(KLATCH_SWAP_SOURCE="$work/swap90" sub 'lowload_starved && echo starved || echo fine')"
if [ "$got" = starved ]; then ok "swap at 90 percent is starved"; else bad "90: $got"; fi
got="$(KLATCH_SWAP_SOURCE="$work/swap90" KLATCH_MEM_SOURCE="$work/mem60" sub 'lowload_starved && echo starved || echo fine')"
if [ "$got" = fine ]; then ok "high swap use with plenty of free memory is not starved (stale swap)"; else bad "stale swap: $got"; fi
got="$(KLATCH_SWAP_SOURCE="$work/swap0" KLATCH_MEM_SOURCE="$work/mem10" sub 'lowload_starved && echo starved || echo fine')"
if [ "$got" = fine ]; then ok "low free memory without swap use is not starved"; else bad "mem only: $got"; fi
got="$(KLATCH_MEM_SOURCE="$work/nothere" sub 'lowload_mem_free_pct')"
if [ "$got" = 100 ]; then ok "an unreadable memory reading counts as all free"; else bad "mem unreadable: $got"; fi
got="$(KLATCH_SWAP_SOURCE="$work/swap90" KLATCH_SWAP_MAX=0 sub 'lowload_starved && echo starved || echo fine')"
if [ "$got" = fine ]; then ok "KLATCH_SWAP_MAX=0 turns the swap rule off"; else bad "max 0: $got"; fi
got="$(KLATCH_SWAP_SOURCE="$work/swap90" KLATCH_SWAP_MAX=95 sub 'lowload_starved && echo starved || echo fine')"
if [ "$got" = fine ]; then ok "KLATCH_SWAP_MAX moves the limit"; else bad "max 95: $got"; fi
got="$(KLATCH_LOAD_SOURCE="$work/lowl" KLATCH_SWAP_SOURCE="$work/swap90" KLATCH_LOWLOAD_CORES=12 sub 'lowload_apply; echo "jobs=${CARGO_BUILD_JOBS:-unset} threads=${LOWLOAD_TEST_THREADS:-unset}"')"
if [ "$got" = "jobs=2 threads=2" ]; then ok "a low load with swap at 90 percent still caps jobs and test threads at 2"; else bad "starved caps: $got"; fi
got="$(KLATCH_LOAD_SOURCE="$work/lowl" KLATCH_SWAP_SOURCE="$work/swap0" KLATCH_LOWLOAD_CORES=12 sub 'lowload_apply; echo "jobs=${CARGO_BUILD_JOBS:-unset} threads=${LOWLOAD_TEST_THREADS:-unset}"')"
if [ "$got" = "jobs=unset threads=unset" ]; then ok "a low load with no swap use keeps the caps lifted"; else bad "quiet caps: $got"; fi
got="$(KLATCH_LOAD_SOURCE="$work/lowl" KLATCH_SWAP_SOURCE="$work/swap90" KLATCH_LOWLOAD_CORES=12 KLATCH_LOAD_WAIT_SECS=2 KLATCH_LOAD_POLL_SECS=1 sub 'lowload_load_guard; echo returned' 2>&1)"
case "$got" in *"swap is 90% used"*"proceeding anyway"*returned) swap_ok=1 ;; *) swap_ok=0 ;; esac
if [ "$swap_ok" = 1 ]; then ok "the load guard waits on swap alone, says so, then proceeds anyway"; else bad "guard on swap: $got"; fi
got="$(KLATCH_LOAD_SOURCE="$work/lowl" KLATCH_SWAP_SOURCE="$work/swap0" KLATCH_LOWLOAD_CORES=12 KLATCH_LOAD_WAIT_SECS=2 sub 'lowload_load_guard; echo returned' 2>&1)"
if [ "$got" = returned ]; then ok "the load guard does not wait when load and swap are both low"; else bad "guard quiet: $got"; fi

echo
if [ "$fails" -eq 0 ]; then echo "all lowload tests passed"; else echo "$fails lowload test(s) failed"; exit 1; fi
