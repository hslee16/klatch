#!/usr/bin/env bash
# Tests for proto/scripts/coordinator-check (#1387). It runs against a FAKE `klatch` on PATH (canned board, asks and
# claims output, every call logged) and a FAKE gh-watch. No real klatch home, no store, no network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cc="${COORDCHECK_TEST_SCRIPT:-$here/coordinator-check}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-coordcheck-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
# The script reads the hook settings of its own repository and of HOME (#2921), so the tests run a COPY in a throwaway
# repository with a throwaway HOME: the real settings and the real klatch are never reached.
repo="$work/repo"; mkdir -p "$repo/proto/scripts" "$repo/.claude" "$work/home/.claude"
cp "$cc" "$repo/proto/scripts/coordinator-check"
cc="$repo/proto/scripts/coordinator-check"
export HOME="$work/home"
unset KLATCH_BIN CLAUDE_PROJECT_DIR
fails=0
ok() { printf '  ok    %s\n' "$1"; }
# grep that reads all its input (no early exit, so no SIGPIPE for the producer under pipefail)
q() { grep "$@" > /dev/null; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

bin="$work/bin"; mkdir -p "$bin"
fake="$work/fake"; mkdir -p "$fake"
cat > "$bin/klatch" <<'SH'
#!/bin/sh
echo "klatch $*" >> "$FAKE_DIR/calls.log"
[ -e "$FAKE_DIR/fail-$1" ] && { echo "klatch: boom in $1" >&2; exit 1; }
cat "$FAKE_DIR/$1.txt" 2> /dev/null
[ -e "$FAKE_DIR/rc-$1" ] && exit "$(cat "$FAKE_DIR/rc-$1")"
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
  if printf '%s\n' "$out" | q "^== $s"; then ok "section $s is printed"; else bad "no section $s: $out"; fi
done
if printf '%s\n' "$out" | q "builder-a last seen 30s"; then ok "the board members are printed"; else bad "board: $out"; fi
if printf '%s\n' "$out" | q "#7 .*decision: which name"; then ok "the open ask is printed"; else bad "ask: $out"; fi
if section ASKS | grep '#7' | q "for coordinator"; then ok "an ask that names the coordinator is flagged"; else bad "flag: $out"; fi
if section STALE | q "src/old.rs.*builder-gone.*seen 7300s ago"; then ok "a claim whose holder was last seen 7300 s ago is stale"; else bad "stale: $out"; fi
if section STALE | q "src/ghost.rs.*not on the board"; then ok "a claim whose holder is not on the board is stale, with the reason"; else bad "ghost: $out"; fi
if section STALE | q "src/a.rs"; then bad "a fresh holder was marked stale"; else ok "a claim of a holder seen 30 s ago is not stale"; fi
if printf '%s\n' "$out" | q "more than 3600s"; then ok "the output says how stale was measured"; else bad "no measure note: $out"; fi
if printf '%s\n' "$out" | q "receiver: down"; then ok "the first line of gh-watch status is printed"; else bad "ghwatch: $out"; fi
if printf '%s\n' "$out" | q "forwarder: down"; then bad "more than the first gh-watch line was printed"; else ok "only the first gh-watch line is printed"; fi
if printf '%s\n' "$out" | q "$long"; then bad "a 200 character message was reprinted in full"; else ok "a message body longer than 120 characters is cut"; fi
if printf '%s\n' "$out" | awk '{ if (length($0) > 200) f = 1 } END { exit f ? 0 : 1 }'; then bad "a line longer than 200 characters"; else ok "no output line is longer than 200 characters"; fi

# control characters in room text never reach the output raw
printf '#9 evil unclaimed 1s: seeking: \033[31mred\007bell\r\n' > "$fake/asks.txt"
run
if LC_ALL=C q "$(printf '[\001-\010\013-\037\177]')" "$work/out"; then bad "a raw control character was printed"; else ok "raw control characters in room text are removed"; fi
printf '#7 builder-a unclaimed 40s: seeking: decision\n' > "$fake/asks.txt"

# caps: 30 asks and 30 claims show 20 lines and '+10 more'
: > "$fake/asks.txt"; : > "$fake/claims.txt"
for i in $(seq 1 30); do echo "#$i builder-a unclaimed 1s: seeking: q$i" >> "$fake/asks.txt"; printf 'p%s\tbuilder-gone\t10s left\t\tscope: *\n' "$i" >> "$fake/claims.txt"; done
run
n_asks="$(section ASKS | grep -c '^  #[0-9]* builder-a')"
if [ "$n_asks" -eq 20 ] && section ASKS | q '+10 more'; then ok "30 asks print 20 lines and a '+10 more' line"; else bad "ask cap n=$n_asks"; fi
n_cl="$(section CLAIMS | grep -c '^  p[0-9]')"
if [ "$n_cl" -eq 20 ] && section CLAIMS | q '+10 more'; then ok "30 claims print 20 lines and '+10 more'"; else bad "claims cap n=$n_cl"; fi
n_st="$(section STALE | grep -c '^  p[0-9]')"
if [ "$n_st" -eq 20 ] && section STALE | q '+10 more'; then ok "30 stale claims print 20 lines and '+10 more'"; else bad "stale cap n=$n_st"; fi

# a failing klatch gives one error line per section and the script still finishes
touch "$fake/fail-board" "$fake/fail-asks" "$fake/fail-claims" "$fake/fail-ghwatch"
run; rc=$?
if [ "$rc" -eq 0 ]; then ok "the script exits 0 when klatch fails (it reports, it does not crash)"; else bad "rc=$rc $(cat "$work/err")"; fi
for s in BOARD ASKS CLAIMS STALE GH-WATCH; do
  body="$(section "$s")"
  if [ "$(printf '%s\n' "$body" | grep -c .)" -eq 1 ] && printf '%s\n' "$body" | q -i "error"; then ok "section $s is one error line"; else bad "section $s: '$body'"; fi
done
if q Traceback "$work/err"; then bad "a traceback was printed"; else ok "no traceback when klatch fails"; fi
rm -f "$fake"/fail-*
# gh-watch status exits non-zero when something is down but prints its findings: the first line is shown with the code
cat > "$bin/gh-watch" <<'SH'
#!/bin/sh
echo "gh-watch $*" >> "$FAKE_DIR/calls.log"
echo "receiver: down"; exit 3
SH
run
if section GH-WATCH | q "receiver: down (exit 3)"; then ok "a failing gh-watch status that printed a line shows it with its exit code"; else bad "gh-watch exit: $(section GH-WATCH)"; fi
# missing klatch binary
FAKE_DIR="$fake" PATH="/usr/bin:/bin" KLATCH_NAME=coordinator COORDCHECK_GH_WATCH=/nonexistent python3 -I "$cc" > "$work/out" 2> "$work/err"; rc=$?
if [ "$rc" -eq 0 ] && q -i "error" "$work/out" && ! q Traceback "$work/err"; then ok "a missing klatch and a missing gh-watch print errors, not a crash"; else bad "missing klatch rc=$rc $(cat "$work/out" "$work/err")"; fi

# --room is passed through
: > "$fake/calls.log"; run --room factory
if q "^klatch board factory" "$fake/calls.log" && q "^klatch asks factory" "$fake/calls.log" && q "^klatch claims factory" "$fake/calls.log"; then ok "--room changes the room of every read"; else bad "room: $(cat "$fake/calls.log")"; fi
: > "$fake/calls.log"; run
if q "^klatch board lobby" "$fake/calls.log"; then ok "the default room is lobby"; else bad "default room: $(cat "$fake/calls.log")"; fi

# which klatch runs (#2921): KLATCH_BIN, then the binary the hooks run, then the default install path, then PATH
mkfake() { # mkfake PATH TAG: a klatch that logs TAG
  mkdir -p "$(dirname "$1")"
  # shellcheck disable=SC2016 # the fake expands these when it runs, not here
  printf '#!/bin/sh\necho "%s $*" >> "$FAKE_DIR/which.log"\nexit 0\n' "$2" > "$1"
  chmod 755 "$1"
}
hooks() { # hooks FILE PROGRAM: a settings file whose SessionStart hook runs PROGRAM
  printf '{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"%s --discover hook --event SessionStart"}]}]}}\n' "$2" > "$1"
}
which_ran() { : > "$fake/which.log"; : > "$fake/calls.log"; run; awk '{print $1}' "$fake/which.log" "$fake/calls.log" | grep -v '^gh-watch$' | sort -u | tr '\n' ' '; }
expect() { got="$(which_ran)"; if [ "$got" = "$1 " ]; then ok "$2"; else bad "$2: ran '$got' $(cat "$work/out")"; fi; }
psettings="$repo/.claude/settings.local.json"; usettings="$HOME/.claude/settings.json"
mkfake "$work/a/klatch" project-hook; mkfake "$work/b/klatch" user-hook; mkfake "$work/c/klatch" override
expect klatch "with no hooks and no default install the klatch on PATH runs"
mkfake "$HOME/.local/share/klatch/klatch" default-install
expect default-install "with no hooks the default install path wins over PATH"
hooks "$usettings" "$work/b/klatch"
expect user-hook "the klatch of the user settings hooks wins over the default install path"
hooks "$psettings" "$work/a/klatch"
expect project-hook "the klatch of the project settings hooks wins over the user settings"
hooks "$psettings" "'$work/a/klatch'"
expect project-hook "a quoted hook program is read"
export KLATCH_BIN="$work/c/klatch"
expect override "KLATCH_BIN wins over the hooks"
unset KLATCH_BIN
mkfake "$repo/bin/klatch" in-repo
hooks "$psettings" "$repo/bin/klatch"
expect user-hook "a hook program inside the repository is not run"
hooks "$psettings" "$work/a/klatch"; chmod 777 "$work/a/klatch"
expect user-hook "a group or world writable hook program is not run"
echo 'not json' > "$psettings"
expect user-hook "a settings file that is not JSON is passed over"
rm -f "$psettings" "$usettings"; rm -rf "$HOME/.local"

# a refusal is printed whole: every line, none cut
cat > "$work/c/klatch" <<SH
#!/bin/sh
echo "klatch: this is /x/klatch, but the installed klatch is /y/$long/klatch; use the installed one" >&2
printf 'Error: refused: last\033 line\n' >&2
exit 1
SH
KLATCH_BIN="$work/c/klatch" run
if section BOARD | q "installed klatch is /y/$long/klatch; use the installed one$"; then ok "a long refusal line is printed uncut"; else bad "refusal cut: $(section BOARD)"; fi
if section ASKS | q "^  Error: refused: last line$"; then ok "every line of the refusal is printed, control characters removed"; else bad "refusal lines: $(section ASKS)"; fi
KLATCH_BIN="$work/nowhere/klatch" run
if section BOARD | q "error: $work/nowhere/klatch not found"; then ok "a KLATCH_BIN that does not exist is named in full"; else bad "missing override: $(section BOARD)"; fi

# no mutation: what the script ran, and what it says it may run, holds no mutating subcommand and no pr merge
banned='post|claim|release|answer|dm|admin|run|worker|join|mute|ask|act|anchor|invite|grant|wake|cross|scope|status|init|consent|view|unmute|review|judge|router|mediator|serve|mcp'
: > "$fake/calls.log"; run
bad_calls="$(grep '^klatch ' "$fake/calls.log" | awk '{print $2}' | grep -E "^($banned)\$" || true)"
if [ -z "$bad_calls" ]; then ok "the klatch commands that ran hold no mutating subcommand ($(grep -c '^klatch ' "$fake/calls.log") calls)"; else bad "mutating calls ran: $bad_calls"; fi
if q '^klatch ' "$fake/calls.log" && ! grep -Ev '^klatch (board|asks|claims|stuck) |^klatch stats [^ ]+ --check$|^gh-watch status$' "$fake/calls.log" | q .; then ok "only board, asks, claims, stuck, stats --check and gh-watch status were called"; else bad "calls: $(cat "$fake/calls.log")"; fi
cmds="$(FAKE_DIR="$fake" PATH="$bin:$PATH" python3 -I "$cc" --print-commands 2>&1)"
if [ -n "$cmds" ]; then ok "--print-commands lists the commands it can run"; else bad "no command list"; fi
if printf '%s\n' "$cmds" | grep '^klatch ' | awk '{print $2}' | q -E "^($banned)\$"; then bad "the command list holds a mutating subcommand: $cmds"; else ok "the script's command list holds no mutating klatch subcommand"; fi
if printf '%s\n' "$cmds" | q 'pr merge\|gh '; then bad "the command list mentions gh: $cmds"; else ok "the command list holds no gh pr merge"; fi
if grep -nE 'pr merge|"(post|claim|release|answer|dm|admin|run|worker|join|mute|ask)"' "$cc" | q .; then bad "the script source names a mutating subcommand: $(grep -nE 'pr merge|"(post|claim|release|answer|dm|admin|run|worker|join|mute|ask)"' "$cc")"; else ok "the script source names no mutating subcommand and no pr merge"; fi
if grep -nE '"(start|install|ensure)"' "$cc" | q .; then bad "the script may start something"; else ok "the script never calls gh-watch start, ensure or install"; fi

# The room's health check (#3058): `stats ROOM --check` exits 0 with nothing, 1 with one line per finding, 2 when it failed.
: > "$fake/calls.log"; run
if q "^klatch stats lobby --check$" "$fake/calls.log" && section "ROOM HEALTH" | q "^  nothing off$"; then ok "a clean room check prints 'nothing off'"; else bad "health clean: $(cat "$work/out")"; fi
printf 'silent-room lobby idle=4000s\nunanswered lobby #7 age=1200s\n' > "$fake/stats.txt"; echo 1 > "$fake/rc-stats"
run
if section "ROOM HEALTH" | q "^  silent-room lobby idle=4000s$" && section "ROOM HEALTH" | q "^  unanswered lobby #7" && ! section "ROOM HEALTH" | q -i error; then ok "the findings of a room check are printed"; else bad "health findings: $(cat "$work/out")"; fi
: > "$fake/stats.txt"; echo 2 > "$fake/rc-stats"
run
if section "ROOM HEALTH" | q "error: .* exited 2" && ! section "ROOM HEALTH" | q "nothing off"; then ok "a room check that could not run is an error, never clean"; else bad "health failed: $(cat "$work/out")"; fi
echo 1 > "$fake/rc-stats"
run
if section "ROOM HEALTH" | q "error: .* exited 1" && ! section "ROOM HEALTH" | q "nothing off"; then ok "exit 1 with no finding is an error"; else bad "health exit 1: $(cat "$work/out")"; fi
rm -f "$fake/rc-stats" "$fake/stats.txt"

# A claim that is old and the only live one of its set is printed (#3048); nothing is ever acted on.
printf 'run7:part-3\tbuilder-a\t500s left\t\tscope: *\theld: 2400s\nsrc/a.rs\tbuilder-a\t500s left\t\tscope: *\theld: 2600s\nsrc/b.rs\tbuilder-a\t500s left\t\tscope: *\theld: 100s\nrun8:part-1\tbuilder-a\t500s left\t\tscope: *\theld: 90s\nrun9:part-2\tbuilder-a\t500s left\t\tscope: *\theld: 3000s\tholder last seen 400s ago\n' > "$fake/claims.txt"
run
if section LONE | q "run7:part-3.*builder-a.*held 2400s"; then ok "the only live claim of its set, held 2400 s, is flagged"; else bad "lone: $(cat "$work/out")"; fi
if section LONE | q "run9:part-2.*held 3000s"; then ok "a holder note after the held time does not hide the claim"; else bad "note: $(cat "$work/out")"; fi
if section LONE | q "src/a.rs"; then bad "a claim with a live sibling in its set was flagged"; else ok "a claim with a live sibling in its set is not flagged"; fi
if section LONE | q "run8"; then bad "a young lone claim was flagged"; else ok "a young lone claim is not flagged"; fi
if section CLAIMS | q "held: 2400s"; then ok "the claim rows keep the held time"; else bad "claims: $(cat "$work/out")"; fi
printf 'run7:part-3\tbuilder-a\t500s left\t\tscope: *\n' > "$fake/claims.txt"
run
if section LONE | q "none"; then ok "a claim whose age is unknown is never flagged"; else bad "unknown age: $(cat "$work/out")"; fi

echo
if [ "$fails" -eq 0 ]; then echo "coordinator-check tests: all passed"; else echo "coordinator-check tests: $fails FAILED"; exit 1; fi
