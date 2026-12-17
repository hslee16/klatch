#!/usr/bin/env bash
# shellcheck disable=SC2016
# (single-quoted scripts for child shells)
# Tests for proto/scripts/build-slot (#2945). The locks are in a temp dir; nothing here builds, touches the real locks or
# the network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
slot="$here/build-slot"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-build-slot-test.XXXXXX")"
trap 'kill -9 "${holder:-0}" 2> /dev/null; rm -rf "$work"' EXIT
# the gate and build-slot itself can run this file: start clean
unset CARGO_BUILD_JOBS RUST_TEST_THREADS NEXTEST_TEST_THREADS KLATCH_BUILD_SLOT_HOLDER KLATCH_BUILD_SLOT_LOCKER KLATCH_HEAVY_LOCK_HOLDER \
  KLATCH_FULL_SPEED KLATCH_HEAVY_WAIT_SECS
export KLATCH_BUILD_SLOT_LOCK="$work/slot.lock" KLATCH_HEAVY_LOCK_DIR="$work/heavy.d" KLATCH_HEAVY_POLL_SECS=0.2
fails=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }

# part 1: two commands started together run one after the other, with the platform's locker and with none
job='echo "start $1" >> "$2"; sleep 1; echo "end $1" >> "$2"'
for locker in "" none; do
  log="$work/serial${locker:-default}.log"
  KLATCH_BUILD_SLOT_LOCKER="$locker" "$slot" sh -c "$job" _ a "$log" > /dev/null 2>&1 &
  one=$!
  KLATCH_BUILD_SLOT_LOCKER="$locker" "$slot" sh -c "$job" _ b "$log" > /dev/null 2>&1 &
  two=$!
  wait "$one" "$two"
  got="$(awk '{ printf "%s ", $1 }' "$log")"
  if [ "$got" = "start end start end " ]; then ok "two commands run one at a time (locker: ${locker:-default})"; else bad "overlap (locker: ${locker:-default}): $got"; fi
done

# part 2: the exit status and the arguments pass through
for want in 0 7; do
  "$slot" sh -c "exit $want"; rc=$?
  if [ "$rc" -eq "$want" ]; then ok "exit status $want passes through"; else bad "exit status $want became $rc"; fi
done
got="$("$slot" printf '[%s]' 'a b' --locked)"
if [ "$got" = "[a b][--locked]" ]; then ok "arguments pass through unchanged"; else bad "arguments: $got"; fi
"$slot" > /dev/null 2>&1; rc=$?
if [ "$rc" -eq 2 ]; then ok "no command is a usage error"; else bad "no command: $rc"; fi

# part 3: the caps and the priority
caps='echo "$CARGO_BUILD_JOBS $RUST_TEST_THREADS"'
got="$("$slot" sh -c "$caps")"
if [ "$got" = "6 6" ]; then ok "jobs and test threads default to 6"; else bad "default caps: $got"; fi
got="$(CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=3 "$slot" sh -c "$caps")"
if [ "$got" = "2 3" ]; then ok "the caller's caps win"; else bad "override: $got"; fi
# nextest does not read RUST_TEST_THREADS, so it needs its own cap (mutation runs use nextest)
nx='echo "$NEXTEST_TEST_THREADS"'
got="$("$slot" sh -c "$nx")"
if [ "$got" = 6 ]; then ok "nextest test threads default to 6"; else bad "nextest default: $got"; fi
got="$(RUST_TEST_THREADS=3 "$slot" sh -c "$nx")"
if [ "$got" = 3 ]; then ok "nextest follows RUST_TEST_THREADS"; else bad "nextest follow: $got"; fi
got="$(NEXTEST_TEST_THREADS=2 "$slot" sh -c "$nx")"
if [ "$got" = 2 ]; then ok "the caller's nextest cap wins"; else bad "nextest override: $got"; fi
base="$(ps -o nice= -p $$ | tr -d ' ')"
got="$("$slot" sh -c 'ps -o nice= -p $$ | tr -d " "')"
if [ "$got" -gt "$base" ] || [ "$base" -ge 19 ]; then ok "the command is niced ($base to $got)"; else bad "nice: $base to $got"; fi
got="$(KLATCH_FULL_SPEED=1 "$slot" sh -c 'echo "${CARGO_BUILD_JOBS:-unset}"')"
if [ "$got" = unset ]; then ok "KLATCH_FULL_SPEED=1 runs the command as it is"; else bad "full speed: $got"; fi

# part 4: nesting and the gate's lock
got="$(KLATCH_HEAVY_WAIT_SECS=5 "$slot" "$slot" echo nested)"
if [ "$got" = nested ]; then ok "a slot inside a slot passes through"; else bad "nested: $got"; fi
lib="$here/lowload.sh"
got="$(KLATCH_HEAVY_WAIT_SECS=5 bash -c 'source "$1"; lowload_lock_trap; lowload_lock_acquire gate && "$2" echo inside' _ "$lib" "$slot")"
if [ "$got" = inside ]; then ok "a slot inside a gate passes through"; else bad "inside a gate: $got"; fi
mkfifo "$work/ready" "$work/go"
bash -c 'source "$1"; lowload_lock_trap; lowload_lock_acquire gate; echo up > "$2"; read -r _ < "$3"' _ "$lib" "$work/ready" "$work/go" &
holder=$!
read -r _ < "$work/ready"
out="$(KLATCH_HEAVY_WAIT_SECS=1 "$slot" echo ran 2>&1)"; rc=$?
if [ "$rc" -eq 1 ] && ! grep -qx ran <<< "$out"; then ok "a slot does not run while a gate holds the heavy-run lock"; else bad "ran over a gate: rc=$rc $out"; fi
echo release > "$work/go"; wait "$holder"

# part 4b: a mkdir(1) that also succeeds when the directory exists does not give a second holder (#3017). uutils mkdir 0.10
# (Ubuntu 26.04) does that when another process creates the directory between its existence check and its own mkdir; the shim
# does it every time, so the test does not depend on the timing or the platform.
mkdir "$work/shim"
printf '#!/bin/sh\nexec /bin/mkdir -p "$@"\n' > "$work/shim/mkdir"
chmod +x "$work/shim/mkdir"
bash -c 'source "$1"; lowload_lock_trap; lowload_lock_acquire gate; echo up > "$2"; read -r _ < "$3"' _ "$lib" "$work/ready" "$work/go" &
holder=$!
read -r _ < "$work/ready"
out="$(PATH="$work/shim:$PATH" KLATCH_HEAVY_WAIT_SECS=1 "$slot" echo ran 2>&1)"; rc=$?
if [ "$rc" -eq 1 ] && ! grep -qx ran <<< "$out"; then ok "a mkdir that succeeds on a held lock gives no second holder"; else bad "two holders with a permissive mkdir: rc=$rc $out"; fi
if [ "$(cat "$KLATCH_HEAVY_LOCK_DIR/pid" 2> /dev/null)" = "$holder" ]; then ok "the holder's pid is not overwritten"; else bad "the holder's pid was overwritten"; fi
echo release > "$work/go"; wait "$holder"

# part 5: a killed slot frees the lock, and nothing is left running
"$slot" sh -c 'kill -9 $PPID' > /dev/null 2>&1
got="$(KLATCH_HEAVY_WAIT_SECS=5 "$slot" echo after 2> /dev/null)"
if [ "$got" = after ]; then ok "a slot that was killed does not keep the lock"; else bad "lock kept after a kill: $got"; fi
if [ ! -d "$KLATCH_HEAVY_LOCK_DIR" ]; then ok "a finished slot removes the heavy-run lock"; else bad "heavy-run lock left"; fi
# every process started here has the temp dir or the build-slot path under test in its command line
# shellcheck disable=SC2009
left="$(ps -Ao pid=,command= | grep -F -e "$work" -e "$slot" | grep -v -e grep -e test-build-slot || true)"
if [ -z "$left" ]; then ok "no process is left behind"; else bad "left behind: $left"; fi

if [ "$fails" -eq 0 ]; then echo "all build-slot tests passed"; else echo "$fails build-slot test(s) failed"; exit 1; fi
