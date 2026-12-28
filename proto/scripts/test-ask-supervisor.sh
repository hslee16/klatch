#!/usr/bin/env bash
# Tests for proto/scripts/ask-supervisor (#1170, part 2 of #671). The supervisor runs against a FAKE `klatch` (answers
# `asks`, `who` and `could-answer` from files, records every call) and a FAKE launcher (records its environment, then ends at
# once or stays until told to). No real claude, no credential, no real klatch home, no network. The waits are bounded
# polls of a file, never a long sleep, so nothing here leaves a `/bin/sleep 3600` behind (#1101) and a loaded machine
# only makes a wait longer (#1142).
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
sup="${ASKSUP_TEST_SUP:-$here/ask-supervisor}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-asksup-test.XXXXXX")"
bgpids=""
cleanup() {
  for p in $bgpids; do kill -9 "$p" 2> /dev/null; done
  pkill -9 -f "$work/" 2> /dev/null
  rm -rf "$work"
}
trap cleanup EXIT
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

bin="$work/bin"; mkdir -p "$bin"
fake="$work/fake"; mkdir -p "$fake"
cat > "$bin/klatch" <<'SH'
#!/bin/sh
echo "klatch $*" >> "$FAKE_DIR/calls.log"
case "$1" in
  asks) [ -e "$FAKE_DIR/asks-fail" ] && exit 1; cat "$FAKE_DIR/asks.txt" 2> /dev/null; exit 0 ;;
  who) [ -e "$FAKE_DIR/who-fail" ] && exit 1; case "$*" in *--probe*) [ -e "$FAKE_DIR/who-no-probe" ] && exit 2 ;; esac; cat "$FAKE_DIR/who.txt" 2> /dev/null; exit 0 ;;
  could-answer)
    [ -e "$FAKE_DIR/could-fail" ] && { echo "klatch: admin-scope" >&2; exit 1; }
    [ -e "$FAKE_DIR/busy-$4" ] && { echo no; echo "busy: $4 holds a live claim and is busy"; exit 0; }
    if grep -qx "$3 $4" "$FAKE_DIR/yes.txt" 2> /dev/null; then echo yes; else echo no; echo "clearance: $4 is not cleared for the room"; fi
    exit 0 ;;
esac
echo "unexpected klatch $*" >&2; exit 9
SH
cat > "$bin/launch" <<'SH'
#!/bin/sh
# one line per start: ask member active, plus anything that must never reach a helper
echo "$ASKSUP_ASK $ASKSUP_MEMBER active=$ASKSUP_ACTIVE room=$ASKSUP_ROOM text=${ASKSUP_TEXT:-none}" >> "$FAKE_DIR/launches.log"
# #1177: a launcher reports what the helper really cost by writing ASKSUP_COST_FILE (the test picks the bytes)
[ -n "${ASKSUP_COST_FILE:-}" ] && echo "cost-file-set" >> "$FAKE_DIR/costenv.log"
[ -n "${ASKSUP_COST_FILE:-}" ] && [ -e "$FAKE_DIR/cost-value" ] && cp "$FAKE_DIR/cost-value" "$ASKSUP_COST_FILE"
[ -e "$FAKE_DIR/launch-fails" ] && exit 3
[ -e "$FAKE_DIR/launch-quick" ] && exit 0
# #2750: a helper that has a process tree four levels deep (launcher, agent, tool shell, tool process)
[ -e "$FAKE_DIR/deep" ] && bash -c 'bash -c "bash -c \"exec /bin/sleep 127.4711\" & wait" & wait' &
n=0 # bounded: a killed test run never writes the stop file (#2939)
while [ ! -e "$FAKE_DIR/stop-$ASKSUP_MEMBER" ] && [ "$n" -lt 600 ]; do /bin/sleep 0.2; n=$((n + 1)); done
exit 0
SH
chmod +x "$bin/klatch" "$bin/launch"

newworld() {
  rm -rf "$fake"; mkdir -p "$fake"
  : > "$fake/asks.txt"; : > "$fake/yes.txt"; : > "$fake/calls.log"; : > "$fake/launches.log"
  touch "$fake/launch-quick"
  rm -rf "$work/state"
}
ask() { printf '#%s %s unclaimed %ss: %s\n' "$1" "$2" "${3:-600}" "${4:-what is the plan}" >> "$fake/asks.txt"; }
yes_for() { printf '%s %s\n' "$1" "$2" >> "$fake/yes.txt"; }
launches() { grep -c '' "$fake/launches.log" | tr -d ' '; }
base_env() {
  export FAKE_DIR="$fake" ASKSUP_KLATCH="$bin/klatch" ASKSUP_LAUNCH="$bin/launch" ASKSUP_ROOM=lobby ASKSUP_CANDIDATES="helper1 helper2"
  export ASKSUP_STATE="$work/state" ASKSUP_POLL_SECS=1 ASKSUP_PAUSE_SECS=0 ASKSUP_MIN_AGE_SECS=0 ASKSUP_MAX_HELPERS=1
  export ASKSUP_START_USD=1 ASKSUP_MAX_TOTAL_USD=100 ASKSUP_HELPER_SECS=3600 ASKSUP_OFF_FILE="$work/off"
  unset ASKSUP_ACTIVE ASKSUP_TEST_DROP_TERMS ASKSUP_TEST_NAP_SLICE
  rm -f "$work/off"
}
run_once() { "$sup" --once > "$fake/out" 2>&1; }
# #1596: a shell started with SIGHUP ignored (a gate run under nohup) passes that on to every child, and bash cannot reset a
# signal that was ignored on entry (trap - HUP does nothing). So the supervisor is started through a tiny exec wrapper that
# restores the default disposition, and the test no longer depends on how it was started.
hup_ignored() { [ "$(sh -c 'kill -HUP $$ 2> /dev/null; echo ignored')" = ignored ]; }
reset_hup() { # command...: run it with SIGHUP at its default disposition (same pid: exec)
  if command -v perl > /dev/null 2>&1; then exec perl -e '$SIG{HUP} = "DEFAULT"; exec @ARGV or die "exec: $!"' -- "$@"
  elif command -v python3 > /dev/null 2>&1; then exec python3 -c 'import os, signal, sys; signal.signal(signal.SIGHUP, signal.SIG_DFL); os.execvp(sys.argv[1], sys.argv[1:])' "$@"
  else exec "$@"; fi
}
run_bg() {
  (reset_hup "$sup") > "$fake/out" 2>&1 & ipid=$!; bgpids="$bgpids $ipid"
  sh "$here/../klatch/tests/common/orphan-guard.sh" $$ "$ipid" 600 > /dev/null 2>&1 & # a killed test run leaves no supervisor behind (#2939)
}
# stop_wait <pid> [seconds]: wait for a process to end, but never forever (#1596). When it is still there after the bound it is
# killed with kill -9 and the test FAILS with a message that names SIGHUP, the usual reason. The exit status is in $stop_rc.
stop_wait() {
  local pid="$1" max=$(( ${2:-30} * 5 )) i=0
  while kill -0 "$pid" 2> /dev/null && [ "$i" -lt "$max" ]; do /bin/sleep 0.2; i=$((i + 1)); done
  if kill -0 "$pid" 2> /dev/null; then
    kill -9 "$pid" 2> /dev/null; wait "$pid" 2> /dev/null; stop_rc=137
    bad "pid $pid did not stop within ${2:-30} s of the signal (killed with kill -9); SIGHUP ignored on entry (the run started under nohup?) is the usual cause: start it from a shell where it is not"
    return 1
  fi
  wait "$pid" 2> /dev/null; stop_rc=$?
  return 0
}
if [ -n "${ASKSUP_TEST_SELFCHECK:-}" ]; then # test seam for test-scripts.sh: only the bounded wait, on a stub that ignores TERM and HUP
  ( trap '' TERM HUP; n=0; while [ "$n" -lt 600 ]; do /bin/sleep 0.2; n=$((n + 1)); done ) & spid=$!
  bgpids="$bgpids $spid"; /bin/sleep 0.5
  kill -TERM "$spid" 2> /dev/null
  stop_wait "$spid" 2
  ( exit 0 ) & qpid=$!
  stop_wait "$qpid" 5 && ok "a process that ends is waited for"
  [ "$fails" -eq 0 ] && exit 0 || exit 1
fi
if hup_ignored; then echo "note: SIGHUP is ignored in this shell (nohup?); the supervisor under test is started with the default disposition"; fi
waitfor() { # file, pattern, seconds (default 60): a loaded machine starts things late
  local i=0 max=$(( ${3:-60} * 5 ))
  while [ "$i" -lt "$max" ]; do grep -q -- "$2" "$1" 2> /dev/null && return 0; /bin/sleep 0.2; i=$((i + 1)); done
  return 1
}
passes() { grep -c '^klatch asks ' "$fake/calls.log" | tr -d ' '; }
more_passes() { # wait until n more whole passes have begun and ended: "nothing was started" then means something
  local want=$(($(passes) + ${1:-2} + 1)) i=0
  while [ "$(passes)" -lt "$want" ] && [ "$i" -lt 300 ]; do /bin/sleep 0.2; i=$((i + 1)); done
  [ "$(passes)" -ge "$want" ]
}
base_env

# ---- usage and setup ----
newworld; base_env
if "$sup" --help > "$fake/out" 2>&1 && grep -q "Usage" "$fake/out"; then ok "--help prints usage and exits 0"; else bad "--help"; fi
"$sup" --no-such-flag > "$fake/out" 2>&1; rc=$?
if [ "$rc" -eq 1 ]; then ok "an unknown flag exits 1"; else bad "unknown flag rc=$rc"; fi
rc=0; ASKSUP_CANDIDATES="" run_once || rc=$?
if [ "$rc" -eq 1 ] && grep -q "ASKSUP_CANDIDATES" "$fake/out"; then ok "no candidate helpers configured: exit 1 and it says which setting"; else bad "no candidates rc=$rc $(cat "$fake/out")"; fi
rc=0; ASKSUP_LAUNCH="" run_once || rc=$?
if [ "$rc" -eq 1 ] && grep -q "ASKSUP_LAUNCH" "$fake/out"; then ok "no launch command and not --dry-run: exit 1"; else bad "no launch rc=$rc"; fi
rc=0; ASKSUP_ROOM='bad room;x' run_once || rc=$?
if [ "$rc" -eq 1 ]; then ok "a room name that is not plain is refused"; else bad "bad room rc=$rc"; fi
rc=0; ASKSUP_CANDIDATES='ok; touch /tmp/x' run_once || rc=$?
if [ "$rc" -eq 1 ]; then ok "a candidate name that is not plain is refused"; else bad "bad candidate rc=$rc"; fi
rc=0; ASKSUP_MAX_TOTAL_USD=lots run_once || rc=$?
if [ "$rc" -eq 1 ]; then ok "a spend cap that is not a number is refused"; else bad "bad spend rc=$rc"; fi
newworld; ask 5 alice; yes_for 5 helper1
rc=0; ASKSUP_ACTIVE=1 run_once || rc=$?
if [ "$rc" -eq 2 ] && [ "$(launches)" -eq 0 ] && ! grep -q '^klatch' "$fake/calls.log"; then ok "run from inside a started helper (ASKSUP_ACTIVE=1) it refuses, exit 2, and touches nothing: a helper never starts a helper"; else bad "active rc=$rc"; fi

# ---- the happy path and what a helper is given ----
newworld
# shellcheck disable=SC2016
ask 5 alice 600 'run $(touch '"$work"'/pwned) now'
yes_for 5 helper1
run_once; rc=$?
if [ "$rc" -eq 0 ] && [ "$(launches)" -eq 1 ] && grep -q '^5 helper1 active=1 room=lobby text=none$' "$fake/launches.log"; then ok "an unanswered ask with a yes from could-answer starts that helper (ASKSUP_ASK, ASKSUP_MEMBER, ASKSUP_ROOM, ASKSUP_ACTIVE=1)"; else bad "happy rc=$rc launches=$(cat "$fake/launches.log") out=$(cat "$fake/out")"; fi
if [ ! -e "$work/pwned" ] && ! grep -q 'pwned' "$fake/launches.log"; then ok "the ask text is data: never run and never passed to the helper"; else bad "ask text leaked or ran"; fi
if grep -q '^klatch could-answer lobby 5 helper1$' "$fake/calls.log"; then ok "the check is the read-only core command: klatch could-answer ROOM ASK MEMBER"; else bad "check call: $(cat "$fake/calls.log")"; fi
if ! grep -qE '^klatch (post|claim|worker|admin|release)' "$fake/calls.log"; then ok "it calls nothing that posts, claims or issues a credential"; else bad "forbidden call: $(cat "$fake/calls.log")"; fi

# ---- the first candidate that could answer is chosen; a no starts nobody ----
newworld; ask 5 alice; yes_for 5 helper2
run_once
if [ "$(launches)" -eq 1 ] && grep -q '^5 helper2 ' "$fake/launches.log" && grep -q 'could-answer lobby 5 helper1' "$fake/calls.log"; then ok "helper1 fails the check, helper2 passes: helper2 is started"; else bad "candidate pick: $(cat "$fake/launches.log")"; fi
newworld; ask 5 alice
run_once
if [ "$(launches)" -eq 0 ] && grep -q 'clearance' "$fake/out"; then ok "no candidate passes: nothing is started and the reason the check gave is shown"; else bad "all no: $(cat "$fake/launches.log") $(cat "$fake/out")"; fi
newworld; ask 5 alice; yes_for 5 helper1; touch "$fake/could-fail"
run_once
if [ "$(launches)" -eq 0 ]; then ok "a could-answer call that fails (for example not the human) starts nobody"; else bad "could-fail started"; fi
newworld; ask 5 alice; yes_for 5 helper1; touch "$fake/asks-fail"
run_once; rc=$?
if [ "$rc" -eq 0 ] && [ "$(launches)" -eq 0 ]; then ok "an asks call that fails starts nobody and is not fatal"; else bad "asks-fail rc=$rc"; fi

# ---- --once does not wait a whole second for a helper that has already ended (#3124) ----
# The 40 --once runs of this file each paid a one second slice while waiting for the helper; a slice of a fifth of a second
# gives the same result (the helper ended, the run ended) in a fraction of the time. The bound is generous (the run, its
# fakes and the process starts take about 0.4 s), and it is far below the old floor of 1.2 s.
newworld; ask 5 alice; yes_for 5 helper1
t0="$EPOCHREALTIME"; run_once; t1="$EPOCHREALTIME"
took_ms="$(awk -v a="${t0/,/.}" -v b="${t1/,/.}" 'BEGIN { printf "%d", (b - a) * 1000 }')"
if [ "$(launches)" -eq 1 ] && [ "$took_ms" -lt 1000 ]; then ok "a --once run with a helper that ends at once is done in under a second (${took_ms} ms)"; else bad "once took ${took_ms} ms, launches=$(launches)"; fi

# ---- which asks are eligible ----
newworld; printf '#5 alice claimed 600s: x\nask cycle: #1 -> #2; bob yields\n' > "$fake/asks.txt"; ask 6 alice 10; yes_for 5 helper1; yes_for 6 helper1
ASKSUP_MIN_AGE_SECS=60 run_once
if [ "$(launches)" -eq 0 ]; then ok "a claimed ask and an ask younger than ASKSUP_MIN_AGE_SECS are left to the room"; else bad "eligibility: $(cat "$fake/launches.log")"; fi
newworld; ask 5 helper2; yes_for 5 helper1
run_once
if [ "$(launches)" -eq 0 ]; then ok "an ask posted by one of the helper identities never starts a helper (no helper-starts-helper)"; else bad "helper ask started"; fi

# ---- caps ----
newworld; ask 5 alice; ask 6 alice; yes_for 5 helper1; yes_for 6 helper2
ASKSUP_MAX_HELPERS=1 ASKSUP_PAUSE_SECS=0 run_once
n1="$(launches)"
newworld; ask 5 alice; ask 6 alice; yes_for 5 helper1; yes_for 6 helper2
ASKSUP_MAX_HELPERS=2 ASKSUP_PAUSE_SECS=0 run_once
n2="$(launches)"
if [ "$n1" -eq 1 ] && [ "$n2" -eq 2 ]; then ok "ASKSUP_MAX_HELPERS bounds helpers at once (1 gives one start, 2 gives two)"; else bad "max helpers n1=$n1 n2=$n2"; fi
newworld; ask 5 alice; ask 6 alice; yes_for 5 helper1; yes_for 6 helper2
ASKSUP_MAX_HELPERS=2 ASKSUP_PAUSE_SECS=100 run_once
if [ "$(launches)" -eq 1 ]; then ok "ASKSUP_PAUSE_SECS: a second helper is not started within the pause of the first"; else bad "pause: $(launches)"; fi
newworld; ask 5 alice; ask 6 alice; yes_for 5 helper1; yes_for 6 helper2
ASKSUP_MAX_HELPERS=5 ASKSUP_START_USD=2 ASKSUP_MAX_TOTAL_USD=3 run_once
if [ "$(launches)" -eq 1 ] && grep -qi 'spend' "$fake/out"; then ok "ASKSUP_MAX_TOTAL_USD: a start that would pass the cap (2 + 2 > 3) is refused, and it says so"; else bad "spend cap: $(launches) $(cat "$fake/out")"; fi
ASKSUP_MAX_HELPERS=5 ASKSUP_START_USD=2 ASKSUP_MAX_TOTAL_USD=3 run_once
if [ "$(launches)" -eq 1 ]; then ok "the spend is kept in ASKSUP_STATE, so a restarted supervisor still counts it"; else bad "spend persisted: $(launches)"; fi
newworld; ask 5 alice; yes_for 5 helper1; touch "$work/off"
run_once
if [ "$(launches)" -eq 0 ] && grep -qi 'off' "$fake/out"; then ok "the off switch (ASKSUP_OFF_FILE exists): nothing is started"; else bad "off switch: $(launches)"; fi
rm -f "$work/off"; run_once
if [ "$(launches)" -eq 1 ]; then ok "removing the off file lets the next pass start the helper"; else bad "off removed: $(launches)"; fi

# ---- the measured cost (#1177): the launcher reports it in ASKSUP_COST_FILE, the fixed charge is the fallback ----
spent_of() { cat "$work/state/spent" 2> /dev/null || echo none; }
same_num() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a == b) }'; } # 0.5 equals 0.50
newworld; ask 5 alice; yes_for 5 helper1; printf '0.5\n' > "$fake/cost-value"
ASKSUP_START_USD=2 run_once
if grep -q cost-file-set "$fake/costenv.log" 2> /dev/null && same_num "$(spent_of)" 0.5; then ok "the helper gets ASKSUP_COST_FILE; the cost it wrote (0.5) replaces the fixed charge (2) in the total"; else bad "measured cost: spent=$(spent_of) env=$(cat "$fake/costenv.log" 2> /dev/null)"; fi
newworld; ask 5 alice; yes_for 5 helper1; printf '7.25' > "$fake/cost-value"
ASKSUP_START_USD=2 ASKSUP_MAX_TOTAL_USD=100 run_once
if same_num "$(spent_of)" 7.25; then ok "a measured cost above the fixed charge is charged too (no trailing newline needed)"; else bad "higher cost: spent=$(spent_of)"; fi
newworld; ask 5 alice; yes_for 5 helper1
ASKSUP_START_USD=2 run_once
if same_num "$(spent_of)" 2; then ok "no cost file written: the fixed per-start charge stays"; else bad "absent cost: spent=$(spent_of)"; fi
# shellcheck disable=SC2016 # the dollar sign is literal junk
for junk in 'lots' '-3' '1e9' '5 USD; touch pwned' '0.5.5' '' '$(touch pwned)' '1000000000000000000000000'; do
  newworld; ask 5 alice; yes_for 5 helper1; printf '%s\n' "$junk" > "$fake/cost-value"
  ASKSUP_START_USD=2 run_once
  if same_num "$(spent_of)" 2 && [ ! -e pwned ] && [ ! -e "$work/pwned" ]; then ok "an unparsable cost ('$junk') is ignored: the fixed charge stays"; else bad "junk cost '$junk': spent=$(spent_of)"; fi
done
newworld; ask 5 alice; yes_for 5 helper1; printf '0.5\nignored text after the number\n' > "$fake/cost-value"
ASKSUP_START_USD=2 run_once
if same_num "$(spent_of)" 2; then ok "a cost file with text after the number is not trusted: the fixed charge stays"; else bad "multi-line cost: spent=$(spent_of)"; fi
newworld; ask 5 alice; yes_for 5 helper1; printf '99999\n' > "$fake/cost-value"
ASKSUP_START_USD=2 ASKSUP_MAX_TOTAL_USD=10 run_once
if same_num "$(spent_of)" 10; then ok "a reported cost is capped at ASKSUP_MAX_TOTAL_USD (99999 counts as 10)"; else bad "capped cost: spent=$(spent_of)"; fi
# the cap reflects reality: with a fixed charge of 2 and a cap of 3 only one start fits; measured at 0.5 a second does
newworld; ask 5 alice; ask 6 alice; yes_for 5 helper1; yes_for 6 helper2; printf '0.5\n' > "$fake/cost-value"
export ASKSUP_MAX_HELPERS=5 ASKSUP_START_USD=2 ASKSUP_MAX_TOTAL_USD=3
run_once; run_once
n1="$(launches)"
printf '3\n' > "$fake/cost-value"; ask 7 alice; yes_for 7 helper1; yes_for 7 helper2
run_once; run_once
n2="$(launches)"
if [ "$n1" -eq 2 ] && [ "$n2" -eq 3 ]; then ok "measured costs free budget the fixed charge would hold (a second start fits at 0.5, not at 2)"; else bad "cap with measured: n1=$n1 n2=$n2 spent=$(spent_of)"; fi
ask 8 alice; yes_for 8 helper1
run_once
if [ "$(launches)" -eq 3 ] && grep -qi 'spend cap' "$fake/out"; then ok "once the measured total reaches the cap no more helpers are started, and it says so"; else bad "after cap: $(launches) spent=$(spent_of) $(cat "$fake/out")"; fi
base_env

# ---- dry run ----
newworld; ask 5 alice; yes_for 5 helper1
ASKSUP_LAUNCH="" "$sup" --dry-run > "$fake/out" 2>&1; rc=$?
if [ "$rc" -eq 0 ] && grep -q 'would start helper1 for ask #5' "$fake/out" && [ "$(launches)" -eq 0 ] && [ ! -e "$work/state" ]; then ok "--dry-run prints what it would start, starts nothing and writes no state"; else bad "dry run rc=$rc $(cat "$fake/out")"; fi

# ---- one helper per ask, a retry only after the first ended ----
newworld; rm -f "$fake/launch-quick"; ask 5 alice; yes_for 5 helper1; yes_for 5 helper2
ASKSUP_TEST_NAP_SLICE=0.2 ASKSUP_MAX_HELPERS=3 ASKSUP_MAX_PER_ASK=2 run_bg
waitfor "$fake/launches.log" '^5 helper1' 60 && s=1 || s=0
more_passes 3 && p=1 || p=0
if [ "$s" -eq 1 ] && [ "$p" -eq 1 ] && [ "$(launches)" -eq 1 ]; then ok "while the helper for an ask is running, no second helper is started for it (3 passes later: still one)"; else bad "second helper while running s=$s launches=$(launches)"; fi
touch "$fake/stop-helper1"
waitfor "$fake/launches.log" '^5 helper2' 60 && r=1 || r=0
touch "$fake/stop-helper2"
more_passes 3 && p=1 || p=0
if [ "$r" -eq 1 ] && [ "$p" -eq 1 ] && [ "$(launches)" -eq 2 ]; then ok "after the first helper ended with the ask still open, one more is started (a different identity), up to ASKSUP_MAX_PER_ASK"; else bad "retry r=$r launches=$(launches)"; fi
kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30

newworld; rm -f "$fake/launch-quick"; touch "$fake/launch-fails"; ask 5 alice; yes_for 5 helper1
ASKSUP_TEST_NAP_SLICE=0.2 ASKSUP_MAX_PER_ASK=1 run_bg
waitfor "$fake/launches.log" '^5 helper1' 60 && s=1 || s=0
more_passes 3 && p=1 || p=0
if [ "$s" -eq 1 ] && [ "$p" -eq 1 ] && [ "$(launches)" -eq 1 ]; then ok "a helper that fails to start still counts: with ASKSUP_MAX_PER_ASK=1 the ask is not tried again"; else bad "failed launch retried: $(launches)"; fi
kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30

# ---- the test knob that shortens a pause (#3105): the scenarios that wait for whole passes use it, the signal tests do not ----
newworld; base_env; ASKSUP_TEST_NAP_SLICE=0.1 run_bg
waitfor "$fake/calls.log" '^klatch asks ' && s=1 || s=0
t0=$SECONDS; more_passes 8 && p=1 || p=0; took=$((SECONDS - t0))
if [ "$s" -eq 1 ] && [ "$p" -eq 1 ] && [ "$took" -le 6 ]; then ok "ASKSUP_TEST_NAP_SLICE=0.1 makes a one second poll a tenth: 8 more passes in under 7 s"; else bad "nap slice s=$s p=$p took=$took passes=$(passes)"; fi
kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30
base_env

# ---- the time limit per helper ----
newworld; rm -f "$fake/launch-quick"; ask 5 alice; yes_for 5 helper1
ASKSUP_HELPER_SECS=2 run_bg
waitfor "$fake/launches.log" '^5 helper1' 60 && s=1 || s=0
hp="$(pgrep -f "$bin/launch" | sed -n 1p)"
gone=0; for _ in $(seq 1 100); do if [ -n "$hp" ] && ! kill -0 "$hp" 2> /dev/null; then gone=1; break; fi; /bin/sleep 0.2; done
if [ "$s" -eq 1 ] && [ "$gone" -eq 1 ] && waitfor "$fake/out" 'time limit' 5; then ok "a helper that runs past ASKSUP_HELPER_SECS is killed (kill -9) and the supervisor says so"; else bad "time limit s=$s gone=$gone hp=$hp out=$(tail -3 "$fake/out")"; fi
kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30

# ---- #2750: the time limit and the stop reach processes deeper than grandchildren ----
for how in limit term; do
  pkill -9 -f '/bin/sleep 127.4711' 2> /dev/null
  newworld; rm -f "$fake/launch-quick"; touch "$fake/deep"; ask 5 alice; yes_for 5 helper1
  if [ "$how" = limit ]; then ASKSUP_HELPER_SECS=2 run_bg; else run_bg; fi
  waitfor "$fake/launches.log" '^5 helper1' 60 && s=1 || s=0
  /bin/sleep 1
  deep_up="$(pgrep -f '/bin/sleep 127.4711' | wc -l | tr -d ' ')"
  if [ "$how" = limit ]; then waitfor "$fake/out" 'time limit' 15 > /dev/null; else kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30; fi
  /bin/sleep 1
  left="$(pgrep -f '/bin/sleep 127.4711' | wc -l | tr -d ' ')"
  if [ "$s" -eq 1 ] && [ "$deep_up" -ge 1 ] && [ "$left" -eq 0 ]; then ok "the $how kills a helper's whole tree, also processes four levels deep"; else bad "deep tree $how s=$s up=$deep_up left=$left"; fi
  pkill -9 -f '/bin/sleep 127.4711' 2> /dev/null
  kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30
done

# ---- #224 scenarios 2 (a helper busy a long time) and 5 (the asker gone before the answer), with fake helpers (#671) ----
# These prove the supervisor's own logic only. No model runs, and nothing here says how a real helper behaves.
gone_from_asks() { grep -v "^#$1 " "$fake/asks.txt" > "$fake/asks.new"; mv "$fake/asks.new" "$fake/asks.txt"; }
started() { grep -c "^$1 " "$fake/launches.log" | tr -d ' '; } # ask -> how many helpers were started for it
stays() { newworld; base_env; rm -f "$fake/launch-quick"; export ASKSUP_TEST_NAP_SLICE=0.2; } # helpers that stay until their stop file is there
end_bg() { kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30; }

stays; ask 5 alice; yes_for 5 helper1
run_bg
waitfor "$fake/launches.log" '^5 helper1' && s=1 || s=0
ask 6 bob; yes_for 6 helper1; yes_for 6 helper2
more_passes 2 && p=1 || p=0
held="$(started 6)"
if [ "$s$p" = 11 ] && [ "$held" -eq 0 ] && grep -q 'ask #6: 1 helper(s) running, the most at once' "$fake/out"; then ok "busy helper: a second ask waits while the only helper slot is taken, and it says why"; else bad "busy slot s=$s p=$p held=$held"; fi
gone_from_asks 5; touch "$fake/stop-helper1"
waitfor "$fake/launches.log" '^6 ' && r=1 || r=0
if [ "$r" -eq 1 ] && [ "$(started 6)" -eq 1 ]; then ok "busy helper: once it ends, the waiting ask gets its helper"; else bad "busy slot freed r=$r $(cat "$fake/launches.log")"; fi
touch "$fake/stop-helper2"; end_bg

stays; ask 5 alice; yes_for 5 helper1
ASKSUP_MAX_HELPERS=2 run_bg
waitfor "$fake/launches.log" '^5 helper1' && s=1 || s=0
ask 6 bob; yes_for 6 helper1; yes_for 6 helper2
waitfor "$fake/launches.log" '^6 ' && r=1 || r=0
if [ "$s$r" = 11 ] && grep -q '^6 helper2 ' "$fake/launches.log"; then ok "busy helper: its identity is not started a second time; another ask goes to another identity"; else bad "busy identity s=$s r=$r $(cat "$fake/launches.log")"; fi
end_bg

stays; ask 5 alice; yes_for 5 helper1
ASKSUP_HELPER_SECS=5 ASKSUP_CANDIDATES=helper1 ASKSUP_START_USD=2 run_bg
waitfor "$fake/launches.log" '^5 helper1' && s=1 || s=0
ask 6 bob; yes_for 6 helper1
waitfor "$fake/launches.log" '^6 helper1' && r=1 || r=0
more_passes 2 && p=1 || p=0
if [ "$s$r$p" = 111 ] && grep -q 'ask #5 passed its time limit' "$fake/out" && [ "$(started 5)" -eq 1 ] && same_num "$(spent_of)" 4; then ok "busy too long: the helper is killed at ASKSUP_HELPER_SECS, the next ask gets the slot, the first is not retried, both starts stay charged"; else bad "busy too long s=$s r=$r p=$p spent=$(spent_of) $(cat "$fake/launches.log")"; fi
end_bg

stays; ask 5 alice; yes_for 5 helper1; touch "$fake/busy-helper1"
ASKSUP_CANDIDATES=helper1 run_bg
more_passes 2 && p=1 || p=0
n0="$(launches)"; spent0="$(spent_of)"
rm -f "$fake/busy-helper1"
waitfor "$fake/launches.log" '^5 helper1' && r=1 || r=0
if [ "$p$r" = 11 ] && [ "$n0" -eq 0 ] && [ "$spent0" = none ] && grep -q 'helper1 could not answer: busy:' "$fake/out"; then ok "a candidate that is busy in the room is not started, charged or counted as a try; it is started once it is free"; else bad "busy verdict p=$p r=$r n0=$n0 spent0=$spent0"; fi
end_bg

# The asker is gone (#2978). klatch keeps its ask open until an answer or the asker's own `closed #N` (DESIGN 25.4), so
# the supervisor reads `klatch who ROOM --all` and skips an ask whose asker said done (`done session ended` is a session
# that ended) or is no longer in the room. Anything less certain counts as alive.
# who <name> <seen seconds ago> [status [age]]: one line as `klatch who` prints it
who() {
  local line
  line="$(printf '%s\tlast seen %ss ago (liveness, not progress)' "$1" "$2")"
  [ -n "${3:-}" ] && line="$line$(printf '\tstatus: %s' "$3")"
  [ -n "${4:-}" ] && line="$line ($4 ago)"
  printf '%s\tmode: unknown (wake: not verified)\tevidence: none\n' "$line" >> "$fake/who.txt"
}
skip_case() { newworld; base_env; ask 5 alice; yes_for 5 helper1; who bystander 3; }
skipped() { # text: the ask was left alone: nothing checked, started, charged, posted or closed, and the reason is shown
  [ "$(launches)" -eq 0 ] && [ "$(spent_of)" = none ] && grep -q "ask #5: the asker alice $1; skipped, the ask stays open" "$fake/out" &&
    ! grep -qE '^klatch (could-answer|post|claim|status)' "$fake/calls.log"
}

skip_case; who alice 40 'done' 40s; run_once
if skipped 'said it is done' && grep -q '^klatch who lobby --all --probe$' "$fake/calls.log"; then ok "asker said done: no helper is started or charged, the ask stays open and the reason is shown"; else bad "done asker: $(cat "$fake/out")"; fi
skip_case; who alice 7200 'done session ended' 2h; run_once
if skipped 'has ended its session'; then ok "asker's session ended: skipped"; else bad "ended session: $(cat "$fake/out")"; fi
skip_case; run_once
if skipped 'is no longer in the room'; then ok "departed asker (not in the room any more): skipped"; else bad "departed: $(cat "$fake/out")"; fi
skip_case; who alice 30 'done for now'; run_once
if skipped 'said it is done'; then ok "a done status with no age shown still counts"; else bad "done no age: $(cat "$fake/out")"; fi

alive() { # label: the helper is started
  run_once
  if [ "$(launches)" -eq 1 ]; then ok "$1: a helper is started"; else bad "$1: $(cat "$fake/out")"; fi
}
skip_case; who alice 3; alive "a live asker"
skip_case; who alice 10800 'idle (auto)' 3h; alive "an idle asker not seen for 3 hours (silence alone is not gone)"
skip_case; who alice 5000; alive "a quiet asker with no status"
skip_case; who alice 3 'done' 12m; alive "an asker seen well after it said done (still running commands)"
skip_case; who alice 3 'working: done soon' 12m; who alice2 40 'done' 40s; alive "a status that only contains done, and a done member whose name merely starts the same"
skip_case; touch "$fake/who-fail"; alive "a who call that fails (in doubt)"
newworld; base_env; ask 5 alice; yes_for 5 helper1; alive "a who that lists no member at all (in doubt)"
skip_case; printf 'something else klatch might print\n' > "$fake/who.txt"; alive "a who output in a shape not understood (in doubt)"

# A session killed without its SessionEnd hook (#3010): `who --probe` marks it `process: exited`, from the process table.
# exited <name> <seen seconds ago> [status [age]] [park]
exited() {
  local line
  line="$(printf '%s\tlast seen %ss ago (liveness, not progress)\tprocess: exited' "$1" "$2")"
  [ -n "${3:-}" ] && line="$line$(printf '\tstatus: %s' "$3")"
  [ -n "${4:-}" ] && line="$line ($4 ago)"
  [ -n "${5:-}" ] && line="$line$(printf '\t%s' "$5")"
  printf '%s\tmode: unknown (wake: not verified)\tevidence: none\n' "$line" >> "$fake/who.txt"
}
skip_case; exited alice 2; run_once
if skipped 'has exited (its process is gone)'; then ok "asker's process killed, seen seconds ago and never said done: no helper is started"; else bad "killed asker: $(cat "$fake/out")"; fi
skip_case; exited alice 9000 'idle (auto)' 3h; run_once
if skipped 'has exited (its process is gone)'; then ok "killed while idle: skipped"; else bad "killed idle: $(cat "$fake/out")"; fi
skip_case; exited alice 40 '' '' 'parked, back in 1h: waiting on CI'; alive "a parked asker is never skipped, even when its process is marked exited"
skip_case; exited alice 3 'done' 12m; alive "a name seen well after it said done, whose old process is gone (in doubt)"
skip_case; exited alice2 3; who alice 3; alive "another member's exited process"
skip_case; who alice 3 'process: exited'; alive "a status that only says process: exited"
skip_case; printf 'alice\tlast seen 3s ago (liveness, not progress)\tstatus: x\tprocess: exited\n' >> "$fake/who.txt"; alive "the mark anywhere but in its own place"
skip_case; who alice 40 'done' 40s; touch "$fake/who-no-probe"; run_once
if skipped 'said it is done' && grep -q '^klatch who lobby --all$' "$fake/calls.log"; then ok "a klatch without --probe: asked again without it, so done is still seen"; else bad "no probe: $(cat "$fake/out")"; fi

newworld; base_env; ask 5 departed 86400; ask 6 alice; yes_for 5 helper1; yes_for 6 helper1; who alice 3
run_once
if [ "$(launches)" -eq 1 ] && [ "$(started 6)" -eq 1 ]; then ok "a skipped ask takes no helper slot: a later live ask gets it"; else bad "slot: $(cat "$fake/launches.log") $(cat "$fake/out")"; fi

skip_case
ASKSUP_LAUNCH="" "$sup" --dry-run > "$fake/out" 2>&1
if grep -q 'ask #5: the asker alice is no longer in the room; skipped' "$fake/out" && ! grep -q 'would start' "$fake/out"; then ok "--dry-run shows a skipped ask and would start nothing for it"; else bad "dry skip: $(cat "$fake/out")"; fi

stays; ask 5 alice; yes_for 5 helper1; who alice 40 'done' 40s
run_bg
more_passes 3 && p=1 || p=0
n="$(grep -c 'ask #5: the asker alice' "$fake/out" | tr -d ' ')"
if [ "$p" -eq 1 ] && [ "$n" -eq 1 ] && [ "$(launches)" -eq 0 ]; then ok "the skip is said once, not on every pass"; else bad "skip repeat p=$p n=$n launches=$(launches)"; fi
: > "$fake/who.txt"; who alice 2
waitfor "$fake/launches.log" '^5 helper1' && r=1 || r=0
if [ "$r" -eq 1 ]; then ok "an asker that is back (done cleared) gets its helper"; else bad "asker back: $(cat "$fake/out")"; fi
touch "$fake/stop-helper1"; end_bg

stays; ask 5 alice; yes_for 5 helper1; yes_for 5 helper2; who alice 3
ASKSUP_MAX_PER_ASK=2 run_bg
waitfor "$fake/launches.log" '^5 helper1' && s=1 || s=0
hp="$(pgrep -f "$bin/launch" | sed -n 1p)"
: > "$fake/who.txt"; who alice 1 'done session ended' 1s
more_passes 2 && p=1 || p=0
alive=0; [ -n "$hp" ] && kill -0 "$hp" 2> /dev/null && alive=1
touch "$fake/stop-helper1"
waitfor "$fake/out" 'helper helper1 for ask #5 ended (0)' && e=1 || e=0
more_passes 2 && q=1 || q=0
if [ "$s$p$alive$e$q" = 11111 ] && [ "$(launches)" -eq 1 ]; then ok "asker gone while its helper works: the helper is left to end by itself and no retry is started"; else bad "gone mid-work s=$s p=$p alive=$alive e=$e q=$q launches=$(launches)"; fi
end_bg

stays; ask 5 alice; yes_for 5 helper1; yes_for 5 helper2
ASKSUP_MAX_PER_ASK=2 run_bg
waitfor "$fake/launches.log" '^5 helper1' && s=1 || s=0
hp="$(pgrep -f "$bin/launch" | sed -n 1p)"
gone_from_asks 5 # the asker closed it on the way out
more_passes 2 && p=1 || p=0
alive=0; [ -n "$hp" ] && kill -0 "$hp" 2> /dev/null && alive=1
touch "$fake/stop-helper1"
waitfor "$fake/out" 'helper helper1 for ask #5 ended (0)' && e=1 || e=0
more_passes 2 && q=1 || q=0
if [ "$s$p$alive$e$q" = 11111 ] && [ "$(launches)" -eq 1 ]; then ok "asker closes the ask while its helper works: the helper is left to end by itself and no retry is started"; else bad "closed mid-work s=$s p=$p alive=$alive e=$e q=$q launches=$(launches)"; fi
end_bg

newworld; base_env; ask 5 departed; yes_for 5 helper1; gone_from_asks 5
run_once
if [ "$(launches)" -eq 0 ] && ! grep -q could-answer "$fake/calls.log"; then ok "asker closed the ask before the pass: nothing is checked or started"; else bad "closed early: $(launches)"; fi
base_env

# ---- signals ----
newworld; rm -f "$fake/launch-quick"; ask 5 alice; yes_for 5 helper1
run_bg
waitfor "$fake/launches.log" '^5 helper1' 60 && s=1 || s=0
hp="$(pgrep -f "$bin/launch" | sed -n 1p)"
t0=$SECONDS
kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30; rc=$stop_rc
took=$((SECONDS - t0))
gone=1; [ -n "$hp" ] && kill -0 "$hp" 2> /dev/null && gone=0
if [ "$s" -eq 1 ] && [ "$rc" -eq 0 ] && [ "$took" -le 10 ] && [ "$gone" -eq 1 ]; then ok "a TERM stops the supervisor with exit 0 in $took s and ends the helper it started"; else bad "term s=$s rc=$rc took=$took gone=$gone"; fi
newworld; rm -f "$fake/launch-quick"; ask 5 alice; yes_for 5 helper1
ASKSUP_TEST_DROP_TERMS=2 run_bg
waitfor "$fake/launches.log" '^5 helper1' 60 && s=1 || s=0
kill -TERM "$ipid" 2> /dev/null; stop_wait "$ipid" 30; rc=$stop_rc
if [ "$s" -eq 1 ] && [ "$rc" -eq 0 ]; then ok "a TERM the worker lost twice is sent again by the small parent and still stops it (#1099)"; else bad "lost term s=$s rc=$rc"; fi
newworld; ASKSUP_POLL_SECS=30 run_bg
waitfor "$fake/calls.log" 'klatch asks' 60 && s=1 || s=0
t0=$SECONDS
kill -HUP "$ipid" 2> /dev/null; stop_wait "$ipid" 30; rc=$stop_rc
took=$((SECONDS - t0))
if [ "$s" -eq 1 ] && [ "$rc" -eq 0 ] && [ "$took" -le 5 ]; then ok "a signal during a 30 s pause between polls stops it at once ($took s)"; else bad "signal in pause s=$s rc=$rc took=$took"; fi
newworld; ASKSUP_POLL_SECS=30 run_bg
waitfor "$fake/calls.log" 'klatch asks' 60 && s=1 || s=0
wpid="$(pgrep -P "$ipid" | sed -n 1p)"
kill -9 "$ipid" 2> /dev/null; wait "$ipid" 2> /dev/null
gone=0; for _ in $(seq 1 100); do if [ -n "$wpid" ] && ! kill -0 "$wpid" 2> /dev/null; then gone=1; break; fi; /bin/sleep 0.2; done
[ "$gone" -eq 0 ] && [ -n "$wpid" ] && kill -9 "$wpid" 2> /dev/null
if [ "$s" -eq 1 ] && [ "$gone" -eq 1 ]; then ok "when the supervisor is killed (kill -9) the worker notices and stops by itself"; else bad "orphan worker s=$s wpid=$wpid gone=$gone"; fi

# ---- nothing is left behind (#1101): no long sleep from this test's processes ----
if pgrep -f "/bin/sleep 3600" > /dev/null 2>&1 && pgrep -fl "/bin/sleep 3600" | grep "$work" > /dev/null; then bad "a /bin/sleep 3600 outlived the run"; else ok "no /bin/sleep 3600 was started by these runs (#1101)"; fi
/bin/sleep 1
leftover="$(pgrep -f "$work/bin/launch" 2> /dev/null | wc -l | tr -d ' ')"
if [ "$leftover" -eq 0 ]; then ok "no helper process is left running after the runs"; else bad "leftover helpers: $leftover"; fi

echo
if [ "$fails" -eq 0 ]; then echo "ask-supervisor tests: all passed"; else echo "ask-supervisor tests: $fails FAILED"; exit 1; fi
