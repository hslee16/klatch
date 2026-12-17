#!/usr/bin/env bash
# Tests for proto/scripts/status-room-plan (#1388, #1337). The script only PRINTS the credential steps for the human and
# checks preconditions; it never runs klatch. A FAKE klatch logs every call, and the tests assert the log stays empty.
# Everything lives in a temp HOME: no real store, no ~/.klatch, no credential, no network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
plan="${STATUSPLAN_TEST_SCRIPT:-$here/status-room-plan}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-statusplan-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }
q() { grep "$@" > /dev/null; }

home="$work/home"
mkdir -p "$home/.claude" "$home/.klatch" "$home/.config"
bin="$work/bin"
mkdir -p "$bin"
cat > "$bin/klatch" <<'SH'
#!/bin/sh
echo "klatch $*" >> "$FAKE_LOG"
exit 0
SH
chmod +x "$bin/klatch"
export FAKE_LOG="$work/calls.log"
: > "$FAKE_LOG"
idir="$home/.config/klatch-status/identities"
shome="$home/.klatch-status"
checkout="$work/checkout"
mkdir -p "$checkout"
git -C "$checkout" init -q 2> /dev/null

# run ARGS...: the script with the good default arguments first, so a test overrides only what it tests
run() {
  HOME="$home" env -u KLATCH_HOME -u KLATCH_NAME -u KLATCH_IDENTITY_FILE "$plan" --klatch-bin "$bin/klatch" \
    --status-home "$shome" --identity-dir "$idir" "$@" > "$work/out" 2> "$work/err"
}
# refused LABEL: the last run exited 2 with a stderr reason and printed not one issue command
refused() {
  local rc=$?
  if [ "$rc" -eq 2 ] && [ -s "$work/err" ] && ! q 'worker issue' "$work/out"; then ok "$1"; else bad "$1 (rc=$rc out=$(head -c 300 "$work/out") err=$(head -c 300 "$work/err"))"; fi
}

[ -x "$plan" ] || { bad "no executable $plan"; echo "FAILED: $fails"; exit 1; }

# 1. the good case
run
rc=$?
out="$(cat "$work/out")"
if [ "$rc" -eq 0 ]; then ok "a good plan exits 0"; else bad "good plan rc=$rc: $(cat "$work/err")"; fi
for want in "worker issue coordinator --clearance public" "worker issue gh-watch --clearance public" "--out $idir/coordinator.bundle" "--out $idir/gh-watch.bundle" \
  "KLATCH_HOME=$shome" "KLATCH_IDENTITY_FILE=$idir/gh-watch.bundle" "evidence: credentialed" "worker revoke coordinator" "worker revoke gh-watch" \
  "install-launchd" "--klatch-home $shome" "--identity-file $idir/gh-watch.bundle" "Never" "--member-kind service" \
  "--max-life 2592000 --member-kind service" "--coordinator-identity-file $idir/coordinator.bundle"; do
  if printf '%s\n' "$out" | q -F -- "$want"; then ok "the plan prints: $want"; else bad "plan lacks '$want'"; fi
done
if ! printf '%s\n' "$out" | q -E -- '--as-member|TYPED name|waits for the build'; then ok "step 6 no longer prints the typed-name wiring or the out-of-date caveat"; else bad "step 6 still has --as-member, TYPED name or 'waits for the build'"; fi
if [ ! -s "$FAKE_LOG" ]; then ok "the plan never ran klatch"; else bad "klatch was run: $(cat "$FAKE_LOG")"; fi
if [ ! -e "$idir" ] && [ ! -e "$shome" ]; then ok "the plan created no directory"; else bad "the plan created a directory"; fi
if ! LC_ALL=C grep -q $'\xe2\x80\x94' "$work/out" "$plan"; then ok "no em dash in the output or the script"; else bad "an em dash"; fi
if ! printf '%s\n' "$out" | q -E 'cat .*bundle|KLATCH_NAME='; then ok "no step reads a bundle or sets KLATCH_NAME"; else bad "a step reads a bundle or sets KLATCH_NAME"; fi
code="$(grep -v '^[[:space:]]*#' "$plan" | grep -vE "printf|echo")"
if ! grep -qE '(^|[[:space:];|&(])(curl|wget|nc|ssh|gh)[[:space:]]' <<< "$code"; then ok "the script runs no network command"; else bad "network command in the script"; fi

# 2. the status store is never ~/.klatch
mkdir -p "$home/real"
ln -s "$home/.klatch" "$home/real/link"
for s in "$home/.klatch" "$home/.klatch/sub" "$home/.KLATCH" "$home/x/.klatch/y" "$home/real/link" "relative/path"; do
  run --status-home "$s"
  refused "refuses status store $s"
done
run --status-home "$checkout/store"
refused "refuses a status store inside a git checkout"
run --status-home "$home/.claude/store"
refused "refuses a status store under ~/.claude"

# 3. identity files: outside any repo, never in ~/.claude or ~/.klatch, in a private directory
run --identity-dir "$checkout/ids"
refused "refuses an identity directory inside a git checkout"
run --identity-dir "$checkout"
refused "refuses an identity directory that is a checkout"
run --identity-dir "$home/.claude/ids"
refused "refuses an identity directory under ~/.claude"
run --identity-dir "$home/.klatch/ids"
refused "refuses an identity directory under ~/.klatch"
run --identity-dir "relative/ids"
refused "refuses a relative identity directory"
mkdir -p "$work/repo/sub"
git -C "$work/repo" init -q
run --identity-dir "$work/repo/sub/ids" --repo "$work/repo"
refused "refuses an identity directory inside --repo"
mkdir -p "$work/plainrepo/sub"
run --identity-dir "$work/plainrepo/sub/ids" --repo "$work/plainrepo"
refused "refuses an identity directory inside --repo even when it is not a git checkout"
ln -s "$checkout" "$home/ckl"
run --identity-dir "$home/ckl/ids"
refused "refuses an identity directory that reaches a checkout through a symlink"
mkdir -p "$idir"
chmod 755 "$idir"
run
refused "refuses an identity directory that others can enter (mode 755)"
chmod 700 "$idir"
run
rc=$?
if [ "$rc" -eq 0 ]; then ok "an existing mode 700 directory is fine"; else bad "700 dir rc=$rc $(cat "$work/err")"; fi
: > "$idir/coordinator.bundle"
chmod 644 "$idir/coordinator.bundle"
run
refused "refuses an existing bundle readable by others (mode 644)"
chmod 600 "$idir/coordinator.bundle"
run
rc=$?
if [ "$rc" -eq 0 ] && ! q 'worker issue coordinator' "$work/out" && q 'worker issue gh-watch' "$work/out" && q -i 'already issued' "$work/out"; then ok "an existing 600 bundle is not issued again, the other still is"; else bad "existing bundle: rc=$rc $(cat "$work/out")"; fi
rm -f "$idir/coordinator.bundle"

# 4. the binary
run --klatch-bin "$work/nope"
refused "refuses a missing klatch binary"
: > "$work/notexec"
run --klatch-bin "$work/notexec"
refused "refuses a klatch binary that is not executable"
run --klatch-bin "relative/klatch"
refused "refuses a relative klatch binary"

# 5. names and numbers
run --coordinator-member same --gh-watch-member same
refused "refuses the same name for both members"
run --coordinator-member 'bad name'
refused "refuses a member name with a space"
run --gh-watch-member ''
refused "refuses an empty member name"
run --room 'a b'
refused "refuses a room name with a space"
run --ttl 0
refused "refuses a ttl of 0"
run --ttl abc
refused "refuses a non-numeric ttl"
run --max-life 99999999
refused "refuses a max life over 30 days"
run --coordinator-member $'coord\ntouch /injected-c'
refused "refuses a coordinator name with a newline"
if ! q 'touch /injected' "$work/out"; then ok "no injected line printed for a coordinator newline"; else bad "coordinator newline injected a line"; fi
run --gh-watch-member $'ghw\ntouch /injected-g'
refused "refuses a gh-watch name with a newline"
if ! q 'touch /injected' "$work/out"; then ok "no injected line printed for a gh-watch newline"; else bad "gh-watch newline injected a line"; fi
run --room $'room\ntouch /injected-r'
refused "refuses a room name with a newline"
if ! q 'touch /injected' "$work/out"; then ok "no injected line printed for a room newline"; else bad "room newline injected a line"; fi
run --identity-dir "$work/ids"$'\ntouch /injected-d'
refused "refuses an identity dir with a newline"
if ! q 'touch /injected' "$work/out"; then ok "no injected line printed for an identity dir newline"; else bad "identity dir newline injected a line"; fi
run --ttl $'5\nabc'
refused "refuses a multi-line ttl"
run --bogus
refused "refuses an unknown option"

echo
if [ "$fails" -eq 0 ]; then echo "status-room-plan tests passed"; exit 0; fi
echo "FAILED: $fails"
exit 1
