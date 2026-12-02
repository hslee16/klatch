#!/usr/bin/env bash
# Tests for proto/scripts/coordinator-check (#1387). It runs against a FAKE `klatch` on PATH (canned board, asks and
# claims output, every call logged) and a FAKE gh-watch. No real klatch home, no store, no network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cc="${COORDCHECK_TEST_SCRIPT:-$here/coordinator-check}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-coordcheck-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

bin="$work/bin"; mkdir -p "$bin"
fake="$work/fake"; mkdir -p "$fake"
cat > "$bin/klatch" <<'SH'
#!/bin/sh
echo "klatch $*" >> "$FAKE_DIR/calls.log"
[ -e "$FAKE_DIR/fail-$1" ] && { echo "klatch: boom in $1" >&2; exit 1; }
cat "$FAKE_DIR/$1.txt" 2> /dev/null
exit 0
SH
chmod +x "$bin/klatch"
cat > "$bin/gh-watch" <<'SH'
#!/bin/sh
echo "gh-watch $*" >> "$FAKE_DIR/calls.log"
[ -e "$FAKE_DIR/fail-ghwatch" ] && exit 4
printf 'receiver: down (127.0.0.1:8787)\nforwarder: down\n'
SH
chmod +x "$bin/gh-watch"

run() { FAKE_DIR="$fake" PATH="$bin:$PATH" KLATCH_NAME=coordinator COORDCHECK_GH_WATCH="$bin/gh-watch" python3 -I "$cc" "$@" > "$work/out" 2> "$work/err"; }
# the lines of one section of the output (header "== NAME ...")
section() { awk -v s="== $1" 'index($0, s)==1{f=1;next} /^== /{f=0} f' "$work/out"; }

long="$(printf 'x%.0s' $(seq 1 200))"
cat > "$fake/board.txt" <<EOF
[board lobby]
asks:
  #7 builder-a unclaimed 40s: seeking: decision: which name, A or B? @coordinator
offers:
  no current offers
members:
  coordinator last seen 1s ago
  builder-a last seen 30s ago
  builder-gone last seen 7300s ago
EOF
cat > "$fake/asks.txt" <<EOF
#7 builder-a unclaimed 40s: seeking: decision: which name, A or B? @coordinator
#8 builder-b unclaimed 10s: seeking: $long
EOF
printf 'src/a.rs\tbuilder-a\t500s left\t\tscope: *\nsrc/old.rs\tbuilder-gone\t100s left\t\tscope: *\nsrc/ghost.rs\tbuilder-ghost\t50s left\t\tscope: *\n' > "$fake/claims.txt"

: > "$fake/calls.log"; run
out="$(cat "$work/out")"
for s in "BOARD" "ASKS" "CLAIMS" "STALE" "GH-WATCH"; do
  if printf '%s\n' "$out" | grep -q "^== $s"; then ok "section $s is printed"; else bad "no section $s: $out"; fi
done
if printf '%s\n' "$out" | grep -q "builder-a last seen 30s"; then ok "the board members are printed"; else bad "board: $out"; fi
if printf '%s\n' "$out" | grep -q "#7 .*decision: which name"; then ok "the open ask is printed"; else bad "ask: $out"; fi
if section ASKS | grep '#7' | grep -q "for coordinator"; then ok "an ask that names the coordinator is flagged"; else bad "flag: $out"; fi
if section STALE | grep -q "src/old.rs.*builder-gone.*seen 7300s ago"; then ok "a claim whose holder was last seen 7300 s ago is stale"; else bad "stale: $out"; fi
if section STALE | grep -q "src/ghost.rs.*not on the board"; then ok "a claim whose holder is not on the board is stale, with the reason"; else bad "ghost: $out"; fi
if section STALE | grep -q "src/a.rs"; then bad "a fresh holder was marked stale"; else ok "a claim of a holder seen 30 s ago is not stale"; fi
if printf '%s\n' "$out" | grep -q "more than 3600s"; then ok "the output says how stale was measured"; else bad "no measure note: $out"; fi
if printf '%s\n' "$out" | grep -q "receiver: down"; then ok "the first line of gh-watch status is printed"; else bad "ghwatch: $out"; fi
if printf '%s\n' "$out" | grep -q "forwarder: down"; then bad "more than the first gh-watch line was printed"; else ok "only the first gh-watch line is printed"; fi
if printf '%s\n' "$out" | grep -q "$long"; then bad "a 200 character message was reprinted in full"; else ok "a message body longer than 120 characters is cut"; fi
if printf '%s\n' "$out" | awk '{ if (length($0) > 200) f = 1 } END { exit f ? 0 : 1 }'; then bad "a line longer than 200 characters"; else ok "no output line is longer than 200 characters"; fi

# control characters in room text never reach the output raw
printf '#9 evil unclaimed 1s: seeking: \033[31mred\007bell\r\n' > "$fake/asks.txt"
run
if LC_ALL=C grep -q "$(printf '[\001-\010\013-\037\177]')" "$work/out"; then bad "a raw control character was printed"; else ok "raw control characters in room text are removed"; fi
printf '#7 builder-a unclaimed 40s: seeking: decision\n' > "$fake/asks.txt"

# caps: 30 asks and 30 claims show 20 lines and '+10 more'
: > "$fake/asks.txt"; : > "$fake/claims.txt"
for i in $(seq 1 30); do echo "#$i builder-a unclaimed 1s: seeking: q$i" >> "$fake/asks.txt"; printf 'p%s\tbuilder-gone\t10s left\t\tscope: *\n' "$i" >> "$fake/claims.txt"; done
run
n_asks="$(section ASKS | grep -c '^  #[0-9]* builder-a')"
if [ "$n_asks" -eq 20 ] && section ASKS | grep -q '+10 more'; then ok "30 asks print 20 lines and a '+10 more' line"; else bad "ask cap n=$n_asks"; fi
n_cl="$(section CLAIMS | grep -c '^  p[0-9]')"
if [ "$n_cl" -eq 20 ] && section CLAIMS | grep -q '+10 more'; then ok "30 claims print 20 lines and '+10 more'"; else bad "claims cap n=$n_cl"; fi
n_st="$(section STALE | grep -c '^  p[0-9]')"
if [ "$n_st" -eq 20 ] && section STALE | grep -q '+10 more'; then ok "30 stale claims print 20 lines and '+10 more'"; else bad "stale cap n=$n_st"; fi

# a failing klatch gives one error line per section and the script still finishes
touch "$fake/fail-board" "$fake/fail-asks" "$fake/fail-claims" "$fake/fail-ghwatch"
run; rc=$?
if [ "$rc" -eq 0 ]; then ok "the script exits 0 when klatch fails (it reports, it does not crash)"; else bad "rc=$rc $(cat "$work/err")"; fi
for s in BOARD ASKS CLAIMS STALE GH-WATCH; do
  body="$(section "$s")"
  if [ "$(printf '%s\n' "$body" | grep -c .)" -eq 1 ] && printf '%s\n' "$body" | grep -qi "error"; then ok "section $s is one error line"; else bad "section $s: '$body'"; fi
done
if grep -q Traceback "$work/err"; then bad "a traceback was printed"; else ok "no traceback when klatch fails"; fi
rm -f "$fake"/fail-*
# gh-watch status exits non-zero when something is down but prints its findings: the first line is shown with the code
cat > "$bin/gh-watch" <<'SH'
#!/bin/sh
echo "gh-watch $*" >> "$FAKE_DIR/calls.log"
echo "receiver: down"; exit 3
SH
run
if section GH-WATCH | grep -q "receiver: down (exit 3)"; then ok "a failing gh-watch status that printed a line shows it with its exit code"; else bad "gh-watch exit: $(section GH-WATCH)"; fi
# missing klatch binary
FAKE_DIR="$fake" PATH="/usr/bin:/bin" KLATCH_NAME=coordinator COORDCHECK_GH_WATCH=/nonexistent python3 -I "$cc" > "$work/out" 2> "$work/err"; rc=$?
if [ "$rc" -eq 0 ] && grep -qi "error" "$work/out" && ! grep -q Traceback "$work/err"; then ok "a missing klatch and a missing gh-watch print errors, not a crash"; else bad "missing klatch rc=$rc $(cat "$work/out" "$work/err")"; fi

# --room is passed through
: > "$fake/calls.log"; run --room factory
if grep -q "^klatch board factory" "$fake/calls.log" && grep -q "^klatch asks factory" "$fake/calls.log" && grep -q "^klatch claims factory" "$fake/calls.log"; then ok "--room changes the room of every read"; else bad "room: $(cat "$fake/calls.log")"; fi
: > "$fake/calls.log"; run
if grep -q "^klatch board lobby" "$fake/calls.log"; then ok "the default room is lobby"; else bad "default room: $(cat "$fake/calls.log")"; fi

# no mutation: what the script ran, and what it says it may run, holds no mutating subcommand and no pr merge
banned='post|claim|release|answer|dm|admin|run|worker|join|mute|ask|act|anchor|invite|grant|wake|cross|scope|status|init|consent|view|unmute|review|judge|router|mediator|serve|mcp'
: > "$fake/calls.log"; run
bad_calls="$(grep '^klatch ' "$fake/calls.log" | awk '{print $2}' | grep -E "^($banned)\$" || true)"
if [ -z "$bad_calls" ]; then ok "the klatch commands that ran hold no mutating subcommand ($(grep -c '^klatch ' "$fake/calls.log") calls)"; else bad "mutating calls ran: $bad_calls"; fi
if grep -q '^klatch ' "$fake/calls.log" && ! grep -v '^klatch \(board\|asks\|claims\|stuck\) \|^gh-watch status$' "$fake/calls.log" | grep -q .; then ok "only board, asks, claims, stuck and gh-watch status were called"; else bad "calls: $(cat "$fake/calls.log")"; fi
cmds="$(FAKE_DIR="$fake" PATH="$bin:$PATH" python3 -I "$cc" --print-commands 2>&1)"
if [ -n "$cmds" ]; then ok "--print-commands lists the commands it can run"; else bad "no command list"; fi
if printf '%s\n' "$cmds" | grep '^klatch ' | awk '{print $2}' | grep -qE "^($banned)\$"; then bad "the command list holds a mutating subcommand: $cmds"; else ok "the script's command list holds no mutating klatch subcommand"; fi
if printf '%s\n' "$cmds" | grep -q 'pr merge\|gh '; then bad "the command list mentions gh: $cmds"; else ok "the command list holds no gh pr merge"; fi
if grep -nE 'pr merge|"(post|claim|release|answer|dm|admin|run|worker|join|mute|ask)"' "$cc" | grep -q .; then bad "the script source names a mutating subcommand: $(grep -nE 'pr merge|"(post|claim|release|answer|dm|admin|run|worker|join|mute|ask)"' "$cc")"; else ok "the script source names no mutating subcommand and no pr merge"; fi
if grep -nE '"(start|install|ensure)"' "$cc" | grep -q .; then bad "the script may start something"; else ok "the script never calls gh-watch start, ensure or install"; fi

echo
if [ "$fails" -eq 0 ]; then echo "coordinator-check tests: all passed"; else echo "coordinator-check tests: $fails FAILED"; exit 1; fi
