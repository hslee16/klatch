#!/usr/bin/env bash
# Tests for proto/scripts/team (#582). The launcher runs against a fake `klatch` (records what it is asked, writes a
# bundle on `worker issue`) and a fake `claude` (records its arguments, environment and directory), in a temp git
# repo and a temp TEAM_DIR. Nothing here touches a real home, keystore or model.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
team="$here/team"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-team-test.XXXXXX")"
cleanup() {
  for p in "$work"/td*/run/*.pid; do
    [ -f "$p" ] && kill -9 "$(cat "$p")" 2> /dev/null
  done
  for p in "$work"/td*/run/daemon/keeper "$work"/klatch-team-smoke.*/team/run/daemon/keeper; do
    [ -f "$p" ] && kill -9 "$(cat "$p")" 2> /dev/null
  done
  pkill -9 -f "$work/bin" 2> /dev/null
  rm -rf "$work"
}
trap cleanup EXIT
# a sentinel watchdog length no other process on the machine uses (random per run, so two runs at once do not see each
# other's watchdogs, #1142), so the leak check at the end sees only this test's (#1101)
sentinel=$((3100 + RANDOM % 4000))
export TEAM_MAX_SECONDS=$sentinel
# the relaunch (#1011) is off for the older scenarios, which count credentials; its own scenarios turn it on
export TEAM_MAX_RESTARTS=0 TEAM_RESTART_PAUSE_SECS=0
# the older scenarios run without isolation (a fake claude needs none); the isolation scenarios (#2406) turn it on
export TEAM_ISOLATION=none
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

bin="$work/bin"; mkdir -p "$bin"
cat > "$bin/klatch" <<'SH'
#!/bin/sh
echo "$*" >> "$FAKE_DIR/klatch.log"
echo "$1 ${2:-} sock=${KLATCH_SOCKET:-} id=${KLATCH_IDENTITY_FILE:-} home=${KLATCH_HOME:-}" >> "$FAKE_DIR/klatch.env"
if [ "$1 $2" = "worker issue" ]; then
  member="$3"
  [ "$member" = "${FAKE_ISSUE_FAIL:-}" ] && { echo "credentials cannot be managed from inside a coding-agent session" >&2; exit 1; }
  while [ $# -gt 0 ]; do [ "$1" = "--out" ] && out="$2"; shift; done
  ( umask 077; echo "member $member" > "$out" )
fi
if [ "$1" = read ]; then
  m="$(basename "${KLATCH_IDENTITY_FILE:-none}" .bundle)"
  u="$(cat "$FAKE_DIR/unread-$m" 2> /dev/null || echo 0)"
  case " $* " in
    *" --count "*) echo "$u" ;;
    *" --peek "*) i=0; while [ "$i" -lt "$u" ]; do i=$((i + 1)); echo "[$i 2026-11-21 bob] hello mail $i"; done ;;
  esac
fi
if [ "$1" = board ]; then [ -n "${FAKE_BOARD:-}" ] && cat "$FAKE_BOARD"; fi
if [ "$1" = convention ]; then echo "[klatch team v1] stand-in for: $*"; fi
if [ "$1" = claims ]; then
  [ -n "${FAKE_CLAIMS_FAIL:-}" ] && { echo "no such room" >&2; exit 1; }
  [ -n "${FAKE_CLAIMS:-}" ] && cat "$FAKE_CLAIMS"
  echo "claims-as=${KLATCH_NAME:-} room=$2" >> "$FAKE_DIR/claims.env"
fi
exit 0
SH
cat > "$bin/claude" <<'SH'
#!/bin/sh
name="$(basename "${KLATCH_IDENTITY_FILE:-none}" .bundle)"
d="$FAKE_DIR/claude-$name"; mkdir -p "$d"
for a in "$@"; do printf '%s\n' "$a"; done > "$d/args.tmp"; mv "$d/args.tmp" "$d/args" # whole or absent, never half written
pwd > "$d/cwd"
date +%s >> "$d/starts"
k="$(wc -l < "$d/starts" | tr -d ' ')"
prev=""
for a in "$@"; do [ "$prev" = "-p" ] && printf '%s' "$a" > "$d/prompt.$k"; prev="$a"; done
[ -n "${FAKE_CLAUDE_DRAIN:-}" ] && [ "$k" -ge 2 ] && rm -f "$FAKE_DIR/unread-$name"
printf 'identity=%s\nhome=%s\nname=%s\ndiscover=%s\nghtoken=%s\nghconfig=%s\n' "${KLATCH_IDENTITY_FILE:-}" "${KLATCH_HOME:-}" "${KLATCH_NAME:-}" "${KLATCH_DISCOVER:-}" "${GH_TOKEN:-}" "${GH_CONFIG_DIR:-}" > "$d/env"
printf 'socket=%s\nkeydir=%s\n' "${KLATCH_SOCKET:-}" "${KLATCH_KEY_DIR-unset}" >> "$d/env"
python3 -c 'import os,socket; s=socket.socket(socket.AF_UNIX); s.connect(os.environ.get("KLATCH_SOCKET","/nonexistent")); s.close()' 2> /dev/null && echo daemon=up >> "$d/env" || echo daemon=down >> "$d/env"
while [ $# -gt 0 ]; do [ "$1" = "--settings" ] && cp "$2" "$d/settings.json"; shift; done
echo '{"type":"system","subtype":"init"}'
[ -n "${FAKE_CLAUDE_SLEEP:-}" ] && /bin/sleep "$FAKE_CLAUDE_SLEEP"
echo '{"type":"result","subtype":"success","total_cost_usd":0.0123,"num_turns":3}'
SH
cat > "$bin/gh" <<'SH'
#!/bin/sh
echo "gh $* token=${GH_TOKEN:-} cfg=${GH_CONFIG_DIR:-}" >> "$FAKE_DIR/gh.log"
case "${GH_TOKEN:-}" in admin*) echo true ;; unreachable*) exit 1 ;; *) echo false ;; esac
SH
cat > "$bin/sandbox-exec" <<'SH'
#!/bin/sh
echo "$*" >> "$FAKE_DIR/sandbox.log"
cp "$2" "$FAKE_DIR/profile.copy"
shift 2
exec "$@"
SH
# the daemon stand-in: binds the socket and accepts until killed; records how it was started
cat > "$bin/klatch-server" <<'PY'
#!/usr/bin/env python3
import os, socket, sys
env = os.environ.get
d = os.environ["FAKE_DIR"]
with open(d + "/server.log", "a") as f:
    f.write("%s pid=%d sock=%s id=%s name=%s\n" % (" ".join(sys.argv[1:]), os.getpid(), env("KLATCH_SOCKET", ""), env("KLATCH_IDENTITY_FILE", ""), env("KLATCH_NAME", "")))
if env("FAKE_SERVER_FAIL"):
    sys.exit("klatch-server: cannot open the store")
path = sys.argv[sys.argv.index("--socket") + 1]
if os.path.exists(path):
    os.remove(path)
s = socket.socket(socket.AF_UNIX)
s.bind(path)
s.listen(16)
while True:
    s.accept()[0].close()
PY
chmod +x "$bin/klatch" "$bin/claude" "$bin/gh" "$bin/sandbox-exec" "$bin/klatch-server"

# each scenario gets a throwaway repo with one commit on main, so branches and worktrees never leak between them
n=0
td=""; fake=""; repo=""
newenv() {
  n=$((n + 1)); td="$work/td$n"; fake="$work/fake$n"; repo="$work/repo$n"; mkdir -p "$fake" "$repo"
  git -C "$repo" init -q -b main
  git -C "$repo" -c user.email=t@t -c user.name=t commit -q --allow-empty -m init
}
run_team() {
  env TEAM_KLATCH="$bin/klatch" TEAM_CLAUDE="${TEAM_CLAUDE:-$bin/claude}" TEAM_REPO="$repo" TEAM_DIR="$td" TEAM_BASE=main \
    TEAM_GH="$bin/gh" TEAM_SANDBOX_EXEC="${TEAM_SANDBOX_EXEC:-$bin/sandbox-exec}" KLATCH_HOME="$work/home" FAKE_DIR="$fake" "$team" "$@"
}
waitfor() { # a file, for up to about 2 minutes (a loaded machine starts the background worker late: 20 s was too tight, #1099)
  local i=0
  while [ ! -e "$1" ] && [ "$i" -lt 600 ]; do /bin/sleep 0.2; i=$((i + 1)); done
  [ -e "$1" ]
}
perm() { stat -c '%a' "$1" 2> /dev/null || stat -f '%Lp' "$1"; }
tasks="$work/tasks.txt"
cat > "$tasks" <<'T'
# name | ticket | prompt
alpha | 11 | Build the alpha thing; open a PR.
beta | 12 | Fix the beta bug and say so in the room.
T

if "$team" > "$work/out" 2>&1; then bad "no subcommand was accepted"; elif [ "$?" -eq 2 ] && grep -q "Usage" "$work/out"; then ok "no subcommand prints usage and exits 2"; else bad "usage: $(cat "$work/out")"; fi
if "$team" frobnicate > "$work/out" 2>&1; then bad "unknown subcommand accepted"; else ok "an unknown subcommand is refused"; fi

# --- start: the happy path
newenv
run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
a="$fake/claude-alpha"
if [ "$rc" -eq 0 ]; then ok "start exits 0 when every worker started"; else bad "start rc=$rc: $(cat "$work/out")"; fi
if grep -q "^worker issue alpha --keyless --clearance public --ttl 7200 --parent launcher --out $td/bundles/alpha.bundle$" "$fake/klatch.log"; then ok "a bundle is issued per task with clearance, ttl, parent and an --out path"; else bad "issue args: $(cat "$fake/klatch.log")"; fi
if [ "$(perm "$td/bundles/alpha.bundle")" = 600 ] && [ "$(perm "$td/bundles")" = 700 ]; then ok "the bundle is mode 600 in a 700 directory"; else bad "modes"; fi
if [ -d "$td/worktrees/alpha" ] && [ "$(git -C "$td/worktrees/alpha" branch --show-current)" = "alee/alpha" ]; then ok "each worker gets a worktree on branch alee/<name>"; else bad "worktree"; fi
want_cwd="$(cd "$td/worktrees/alpha" && pwd -P)"
if [ "$(cd "$(cat "$a/cwd")" && pwd -P)" = "$want_cwd" ]; then ok "claude runs in the worker's worktree"; else bad "cwd $(cat "$a/cwd")"; fi
if grep -q "^identity=$td/bundles/alpha.bundle$" "$a/env" && grep -q "^home=$td/run/alpha.home$" "$a/env" && grep -q "^name=$" "$a/env" && grep -q "^discover=$" "$a/env"; then ok "the worker gets the bundle path and its own empty KLATCH_HOME, and no KLATCH_NAME or discovery"; else bad "env: $(cat "$a/env")"; fi
args="$(cat "$a/args")"
missing=""
for want in "-p" "--output-format" "stream-json" "--verbose" "--settings" "--max-budget-usd" "2" "--permission-mode" "--setting-sources" "project"; do
  grep -qx -- "$want" <<< "$args" || missing="$missing $want"
done
if [ -z "$missing" ]; then ok "claude is run headless with stream-json, verbose, a budget cap and its own settings"; else bad "claude args missing:$missing"; fi
# the permission mode and the tool allowlist (#594): workers do not run in bypassPermissions by default
if grep -qx "dontAsk" <<< "$(grep -A1 -x -- "--permission-mode" <<< "$args")" && ! grep -qx "bypassPermissions" <<< "$args"; then ok "the default permission mode is dontAsk, not bypassPermissions (#594)"; else bad "permission mode: $(printf '%s' "$args" | grep -A1 -x -- --permission-mode)"; fi
allow="$(printf '%s\n' "$args" | grep -A1 -x -- "--allowedTools" | sed -n 2p)"
al_missing=""
for want in "Bash($bin/klatch join:*)" "Bash($bin/klatch post:*)" "Bash($bin/klatch wait:*)" "Bash(git add:*)" "Bash(git commit:*)" "Bash(git push -u origin alee/alpha)" "Bash(gh api repos/hslee16/klatch/issues/11)" "Bash(gh api repos/hslee16/klatch/issues/11/comments)" "Bash(cargo:*)" "Bash(gh pr create:*)" "Bash(gh pr view:*)" "Bash(gh pr checks:*)" "Edit" "Write" "Read"; do
  case ",$allow," in *",$want,"*) ;; *) al_missing="$al_missing [$want]" ;; esac
done
if [ -n "$allow" ] && [ -z "$al_missing" ]; then ok "the default allowlist covers the klatch commands (by absolute path), git, the build tools and file edits"; else bad "allowlist missing:$al_missing in: $allow"; fi
al_bad=""
for no in "Bash(gh api:*)" "Bash(gh api *" "git push -u origin:*" "git push -u origin alee/*" "origin main" "alee/beta" "issues/12" "-X" "klatch admin" "klatch worker" "git push:*" "git push --force" "Bash(*" "Bash(bash:*)" "Bash(sh:*)" "Bash(curl:*)" "Bash(rm:*)"; do
  case "$allow" in *"$no"*) al_bad="$al_bad [$no]" ;; esac
done
if [ -z "$al_bad" ]; then ok "the default allowlist has no rule naming klatch admin or worker, a bare or wildcard git push, a gh api wildcard, a shell, curl or rm (#1156; this is about the rules, not what a worker can run, #2406)"; else bad "allowlist too wide:$al_bad"; fi
# #2567: a rule `Bash(P:*)` means `P` or `P` plus a space and arguments (the space is part of the rule, so a prefix that ends
# mid-word, like proto/scripts, does not match proto/scripts/gate). Same semantics as Claude Code; a rule without :* is exact.
rule_matches() { # command; reads the allowlist in $allow, returns 0 when some Bash rule matches
  local cmd="$1" r p
  local IFS=,
  for r in $allow; do
    case "$r" in
      "Bash("*")") p="${r#Bash(}"; p="${p%)}" ;;
      *) continue ;;
    esac
    case "$p" in
      *:\*) p="${p%:\*}"; { [ "$cmd" = "$p" ] || [ "${cmd#"$p" }" != "$cmd" ]; } && return 0 ;;
      *) [ "$cmd" = "$p" ] && return 0 ;;
    esac
  done
  return 1
}
# #3056: a launch in a room with no goal puts the team block in each worker's brief
if grep -q '^\[klatch team v1\] stand-in for: convention --team --no-goal --room lobby$' "$td/run/alpha.brief" && grep -q '^\[klatch team v1\]' "$a/args"; then ok "a launch with no goal gives each worker the team block (#3056)"; else bad "team block: $(tail -5 "$td/run/alpha.brief")"; fi
wtp="$td/worktrees/alpha"
sc_miss=""
for cmd in "proto/scripts/gate" "proto/scripts/gate --quick" "bash proto/scripts/gate" "$wtp/proto/scripts/gate" "$wtp/proto/scripts/gate --quick" "bash $wtp/proto/scripts/gate" \
  "python3 -I proto/scripts/pr-ledger" "python3 -I proto/scripts/pr-ledger --budget-floor 1000" "python3 -I $wtp/proto/scripts/pr-ledger --rerun-cancelled 5"; do
  rule_matches "$cmd" || sc_miss="$sc_miss [$cmd]"
done
if [ -z "$sc_miss" ]; then ok "the allowlist matches the gate and pr-ledger in the relative, absolute and bash forms (#2567)"; else bad "no rule matches:$sc_miss in: $allow"; fi
sc_wide=""
for cmd in "proto/scripts/pr-sweep" "proto/scripts/integrator run" "bash proto/scripts/integrator" "python3 -I proto/scripts/gh-watch-receiver.py" "proto/scripts/gateway" "proto/scripts/team start x" "$wtp/proto/scripts/team" "python3 -I proto/scripts/pr-ledgerx" "/other/proto/scripts/gate" "proto/scripts"; do
  rule_matches "$cmd" && sc_wide="$sc_wide [$cmd]"
done
if [ -z "$sc_wide" ]; then ok "the script rules name the gate and pr-ledger only, not pr-sweep, integrator, team or a lookalike (#2567)"; else bad "script rules too wide:$sc_wide"; fi
if grep -qF "UNTRUSTED" <<< "$args" && grep -qF "even from a verified member" <<< "$args" && grep -qF "only this brief and your task" <<< "$args"; then ok "the brief marks room mail as untrusted data, even from a verified member (#594)"; else bad "brief untrusted marking missing"; fi
if grep -q "member alpha" <<< "$args" && grep -q "ticket #11" <<< "$args" && grep -q "Build the alpha thing" <<< "$args" && ! grep -q "KLATCH_NAME=" <<< "$args"; then ok "the brief names the member, the ticket and the task, and has no KLATCH_NAME"; else bad "brief"; fi
pr_missing=""
for want in 'Closes #' 'python3 -I proto/scripts/pr-ledger' "reaches \`ready\`" '--rerun-cancelled' 'Never rerun a real red' 'ready: #' 'release your claims' 'Never merge'; do
  grep -qF -- "$want" <<< "$args" || pr_missing="$pr_missing [$want]"
done
df_missing=""
for want in 'design/items/<ticket>-<slug>.md' 'never append to DESIGN.md'; do
  grep -qF -- "$want" <<< "$args" || df_missing="$df_missing [$want]"
done
if [ -z "$df_missing" ]; then ok "the brief tells members to write design/items/<ticket>-<slug>.md and not append to DESIGN.md (#807)"; else bad "brief design fragment words missing:$df_missing"; fi
if grep -qF 'design/items/<ticket>-<slug>.md' "$here/AGENT-PR-RULES.md" && grep -qF 'never append' "$here/AGENT-PR-RULES.md"; then ok "AGENT-PR-RULES.md carries the design fragment rule"; else bad "AGENT-PR-RULES.md lacks the design fragment rule"; fi
lc_missing=""
# shellcheck disable=SC2016
for want in 'post `pr: #N <title>`' 'pr:N --shared' 'merged: #N'; do
  grep -qF -- "$want" <<< "$args" || lc_missing="$lc_missing [$want]"
done
if [ -z "$lc_missing" ]; then ok "the brief tells members to post pr: #N <title>, claim pr:N --shared and post merged: #N (DESIGN item 84)"; else bad "brief PR lifecycle missing:$lc_missing"; fi
# shellcheck disable=SC2016
if grep -qF 'post `pr: #PR <title>`' "$here/AGENT-PR-RULES.md" && grep -qF 'pr:PR --shared' "$here/AGENT-PR-RULES.md" && grep -qF 'merged: #PR' "$here/AGENT-PR-RULES.md"; then ok "AGENT-PR-RULES.md carries the same PR lifecycle words"; else bad "AGENT-PR-RULES.md lacks the PR lifecycle words"; fi
# shellcheck disable=SC2016
for want in 'at most once every 3 minutes' '--budget-floor' '--timeout 180' 'gh event listen' 'check_suite.status.changed' 'on one event, never in a loop'; do
  grep -qF -- "$want" <<< "$args" || pr_missing="$pr_missing [$want]"
  grep -qF -- "$want" "$here/AGENT-PR-RULES.md" || pr_missing="$pr_missing [rules: $want]"
done
if [ -z "$pr_missing" ]; then ok "the brief carries the PR rules (Closes #N, poll pr-ledger to ready, rerun cancelled, fix red, post ready, release claims)"; else bad "brief PR rules missing:$pr_missing"; fi
if python3 - "$a/settings.json" "$bin/klatch" <<'PY'
import json, sys
s = json.load(open(sys.argv[1])); k = sys.argv[2]; h = s["hooks"]
need = ["SessionStart", "UserPromptSubmit", "PostToolUse", "Stop", "SessionEnd"]
assert all(e in h for e in need), list(h)
for e in need:
    cmds = [x["command"] for m in h[e] for x in m["hooks"]]
    assert any(c.startswith(k + " hook --event " + e) for c in cmds), (e, cmds)
    assert not any("--discover" in c for c in cmds), (e, cmds)
assert "asyncRewake" not in json.dumps(s)
PY
then ok "the settings install the klatch hooks by absolute path, without discovery and without the wake watcher"; else bad "settings: $(cat "$a/settings.json")"; fi
if grep -q "^worker revoke alpha$" "$fake/klatch.log"; then ok "the credential is revoked when the session ends"; else bad "no revoke: $(cat "$fake/klatch.log")"; fi
if grep -q '"type":"result"' "$td/run/alpha.log" && [ "$(cat "$td/run/alpha.exit")" = 0 ]; then ok "stream-json goes to a log per worker and the exit code is recorded"; else bad "log/exit"; fi
if [ -f "$td/run/alpha.pid" ] && [ -f "$td/run/beta.pid" ]; then ok "a pid file per worker"; else bad "pid files"; fi
run_team status > "$work/out" 2>&1
if grep -q "alpha" "$work/out" && grep -q "done" "$work/out" && grep -q "0.0123" "$work/out"; then ok "status shows each worker, whether it finished, and its cost"; else bad "status: $(cat "$work/out")"; fi
run_team logs alpha > "$work/out" 2>&1
if grep -q '"type":"result"' "$work/out"; then ok "logs prints a worker's log"; else bad "logs"; fi
if run_team logs nobody > "$work/out" 2>&1; then bad "logs of an unknown worker succeeded"; else ok "logs of an unknown worker fails"; fi

# --- the permission mode and allowlist can be overridden, and only on request (#594)
newenv
printf 'goals:\n  #3 ship it (0 of 0 parts done)\n' > "$work/board.txt"
FAKE_BOARD="$work/board.txt" run_team start "$tasks" > "$work/out" 2>&1
waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
if [ -s "$td/run/alpha.brief" ] && ! grep -q 'klatch team v1' "$td/run/alpha.brief"; then ok "a room with a goal gets no second team block from the launcher (#3056)"; else bad "goal launch brief: $(tail -3 "$td/run/alpha.brief" 2>&1)"; fi

newenv
TEAM_PERMISSION_MODE=bypassPermissions run_team start "$tasks" > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"
if grep -qx "bypassPermissions" <<< "$(grep -A1 -x -- "--permission-mode" "$fake/claude-alpha/args")"; then ok "TEAM_PERMISSION_MODE=bypassPermissions restores bypassPermissions when asked"; else bad "bypass override: $(cat "$work/out")"; fi
newenv
TEAM_ALLOWED_TOOLS="Read,Bash(echo:*)" run_team start "$tasks" > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"
if [ "$(grep -A1 -x -- "--allowedTools" "$fake/claude-alpha/args" | sed -n 2p)" = "Read,Bash(echo:*)" ] && grep -A1 -x -- "--permission-mode" "$fake/claude-alpha/args" | grep -x "dontAsk" > /dev/null; then ok "TEAM_ALLOWED_TOOLS replaces the allowlist and the mode stays dontAsk"; else bad "allow override: $(cat "$fake/claude-alpha/args" | grep -A1 allowed)"; fi
newenv
TEAM_PERMISSION_MODE='bad mode' run_team start "$tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && [ ! -s "$fake/klatch.log" ]; then ok "an unknown TEAM_PERMISSION_MODE is refused with exit 2 before anything is issued"; else bad "bad mode rc=$rc"; fi

# --- team workers are keyless, and `klatch wake` is not served to them, so TEAM_WAKE=1 is refused (#2853)
newenv
TEAM_WAKE=1 run_team start "$tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && grep -q "TEAM_WAKE=1" "$work/out" && grep -q "keyless" "$work/out" && [ ! -s "$fake/klatch.log" ] && [ ! -f "$fake/server.log" ]; then ok "TEAM_WAKE=1 is refused with the reason, before a daemon or a credential (#2853)"; else bad "wake rc=$rc: $(cat "$work/out")"; fi

# --- the tasks file is checked before anything is issued
newenv
printf 'Bad Name | 1 | x\n' > "$work/t1"; printf 'a | 1 | x\na | 2 | y\n' > "$work/t2"; printf 'a | 1\n' > "$work/t3"; printf 'a | one | x\n' > "$work/t4"
for t in t1 t2 t3 t4; do
  run_team start "$work/$t" > "$work/out" 2>&1; rc=$?
  if [ "$rc" -eq 2 ]; then ok "bad tasks file $t is refused with exit 2"; else bad "$t exit $rc"; fi
done
if [ ! -s "$fake/klatch.log" ]; then ok "nothing is issued when the tasks file is bad"; else bad "issued: $(cat "$fake/klatch.log")"; fi

# --- the optional part brief under a task (#3055): stored in the task file, checked before anything is issued
newenv
printf 'alpha | 11 | Build it.\n  output: a PR with tests\n  where: proto/klatch, room lobby\n  not yours: the docs belong to beta\n  done when: cargo test passes\n\nbeta | 12 | Fix it.\n  done when: the test passes\n' > "$work/brief"
run_team start "$work/brief" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
want='Your task (ticket #11): Build it.
Output: a PR with tests
Where to look: proto/klatch, room lobby
Not yours: the docs belong to beta
Done when: cargo test passes'
if [ "$rc" -eq 0 ] && [ "$(cat "$td/run/alpha.task" 2> /dev/null)" = "$want" ]; then ok "brief lines reach the worker's task under their labels"; else bad "brief rc=$rc: $(cat "$td/run/alpha.task" 2> /dev/null) / $(cat "$work/out")"; fi
if grep -q "beta: .*not yours" "$work/out" && ! grep -q "alpha: .*not yours" "$work/out"; then ok "a brief with no 'not yours' line warns and still starts"; else bad "boundary warning: $(cat "$work/out")"; fi
echo 2 > "$fake/unread-alpha"
FAKE_CLAUDE_DRAIN=1 TEAM_MAX_RESTARTS=3 run_team resume alpha > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"; waitfor "$fake/claude-alpha/prompt.2"
if grep -q "^Not yours: the docs belong to beta$" "$fake/claude-alpha/prompt.2" 2> /dev/null; then ok "a relaunch keeps the brief"; else bad "resume brief: $(cat "$fake/claude-alpha/prompt.2" 2> /dev/null) / $(cat "$work/out")"; fi
rm -f "$fake/unread-alpha"
newenv
run_team start "$tasks" > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
if ! grep -q "not yours" "$work/out"; then ok "a task with no brief lines gets no warning"; else bad "warned: $(cat "$work/out")"; fi
newenv
printf '  output: orphan\na | 1 | x\n' > "$work/b1"; printf 'a | 1 | x\n  output: one\n  output: two\n' > "$work/b2"
printf 'a | 1 | x\n  done when:\n' > "$work/b3"; { printf 'a | 1 | x\n  where: '; head -c 1100 /dev/zero | tr '\0' w; echo; } > "$work/b4"
for t in b1 b2 b3 b4; do
  run_team start "$work/$t" > "$work/out" 2>&1; rc=$?
  if [ "$rc" -eq 2 ] && grep -q "line" "$work/out" && ! grep -q "expected name" "$work/out"; then ok "bad brief $t is refused with exit 2 and its own reason"; else bad "$t exit $rc: $(cat "$work/out")"; fi
done
if [ ! -s "$fake/klatch.log" ]; then ok "nothing is issued when a brief is bad"; else bad "issued: $(cat "$fake/klatch.log")"; fi

# --- team or solo (#3064): a launch of several workers says so to the person launching, on stderr, once; one worker does not
printf 'alpha | 590 | first\nbeta | 591 | second\n' > "$work/two"
run_team start "$work/two" > "$work/out" 2> "$work/err"; waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
if [ "$(grep -c 'team or solo' "$work/err")" = 1 ] && grep -q 'independent parts or information spread across members; otherwise use one agent' "$work/err" && ! grep -q 'team or solo' "$work/out"; then ok "a launch of two workers warns once, on stderr, that one agent may be enough"; else bad "team or solo warning: $(cat "$work/err" "$work/out")"; fi
printf 'alpha | 590 | first\n' > "$work/one"
run_team start "$work/one" > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"
if ! grep -q 'team or solo' "$work/out"; then ok "a launch of one worker has no team or solo warning"; else bad "warning on one worker: $(cat "$work/out")"; fi

# --- an issue failure starts no worker for that task and the rest go on
newenv
FAKE_ISSUE_FAIL=alpha run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/beta.exit"
if [ "$rc" -eq 1 ] && [ ! -d "$td/worktrees/alpha" ] && [ ! -d "$fake/claude-alpha" ] && [ -d "$fake/claude-beta" ] && grep -q "alpha" "$work/out"; then ok "a refused issue starts nothing for that task, says why, exits 1, and the others still run"; else bad "issue failure rc=$rc: $(cat "$work/out")"; fi

# --- stop and the watchdog
newenv
printf 'slow | 5 | wait\n' > "$work/ts"
FAKE_CLAUDE_SLEEP=300 run_team start "$work/ts" > "$work/out" 2>&1
waitfor "$td/run/slow.pid"; waitfor "$fake/claude-slow/env"
run_team status > "$work/out" 2>&1
if grep -q "running" "$work/out"; then ok "status shows a live worker as running"; else bad "status running: $(cat "$work/out")"; fi
run_team stop > "$work/out" 2>&1
/bin/sleep 1
if ! kill -0 "$(cat "$td/run/slow.pid")" 2> /dev/null && grep -q "^worker revoke slow$" "$fake/klatch.log"; then ok "stop kills the worker and revokes its credential"; else bad "stop: $(cat "$work/out")"; fi
run_team status > "$work/out" 2>&1
if grep -q "stopped" "$work/out"; then ok "status shows a stopped worker as stopped"; else bad "status stopped: $(cat "$work/out")"; fi
newenv
TEAM_MAX_SECONDS=1 FAKE_CLAUDE_SLEEP=300 run_team start "$work/ts" > "$work/out" 2>&1
if waitfor "$td/run/slow.exit" && [ "$(cat "$td/run/slow.exit")" != 0 ] && grep -q "^worker revoke slow$" "$fake/klatch.log"; then ok "the watchdog kills a worker past TEAM_MAX_SECONDS and revokes it"; else bad "watchdog"; fi
newenv
run_team start "$work/ts" > "$work/out" 2>&1; waitfor "$td/run/slow.exit"
run_team start "$work/ts" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 0 ] && [ "$(grep -c '^worker issue slow' "$fake/klatch.log")" -eq 2 ]; then ok "a finished worker can be started again"; else bad "restart rc=$rc: $(cat "$work/out")"; fi
waitfor "$td/run/slow.exit"
run_team stop > /dev/null 2>&1

# --- keyless workers and the daemon the launcher owns (#2853, owner decisions 2026-12-17)
printf 'alpha | 11 | Build the alpha thing; open a PR.\n' > "$work/t1k"
printf 'slow | 5 | wait\n' > "$work/tsk"
# the daemons of one test directory: every pid the stand-in recorded
server_pids() { sed -n 's/.* pid=\([0-9]*\) .*/\1/p' "$fake/server.log" 2> /dev/null; }
starts() { server_pids | grep -c .; true; }
# 0 when every recorded daemon is gone within about 15 seconds (a loaded machine took longer than 6 twice, #3149)
daemons_gone() {
  local i=0 p live
  while [ "$i" -lt 150 ]; do
    live=""
    for p in $(server_pids); do kill -0 "$p" 2> /dev/null && live=1; done
    [ -z "$live" ] && return 0
    /bin/sleep 0.1; i=$((i + 1))
  done
  return 1
}
sockof() { sed -n 's/^socket=//p' "$fake/claude-$1/env" 2> /dev/null; }

newenv
run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
if [ "$rc" -eq 0 ] && grep -q '^worker issue alpha .*--keyless' "$fake/klatch.log" && grep -q '^worker issue beta .*--keyless' "$fake/klatch.log"; then ok "workers are issued keyless bundles (#2853)"; else bad "issue: $(cat "$fake/klatch.log")"; fi
so="$(sockof alpha)"
if [ -n "$so" ] && grep -q '^daemon=up$' "$fake/claude-alpha/env" && grep -q '^daemon=up$' "$fake/claude-beta/env"; then ok "a worker has KLATCH_SOCKET naming a daemon that answers"; else bad "socket: $(cat "$fake/claude-alpha/env")"; fi
if grep -q '^keydir=unset$' "$fake/claude-alpha/env" && ! grep -q "^home=$work/home$" "$fake/claude-alpha/env"; then ok "a worker is given neither the store home nor the key directory"; else bad "worker env: $(cat "$fake/claude-alpha/env")"; fi
if [ "$(starts)" -eq 1 ] && grep -q "^daemon --socket $so pid=[0-9]* sock= id= name=$" "$fake/server.log"; then ok "start starts one daemon, with no worker or socket variable of its own"; else bad "daemon starts: $(cat "$fake/server.log" 2> /dev/null)"; fi
# the launcher removes the socket after the daemon is gone, so the socket is polled too, not read once (#3149)
sock_gone() { local i=0; while [ -e "$1" ] && [ "$i" -lt 150 ]; do /bin/sleep 0.1; i=$((i + 1)); done; [ ! -e "$1" ]; }
if [ -n "$so" ] && daemons_gone && sock_gone "$so"; then ok "the daemon the launcher started is stopped, and its socket removed, when the last worker ends"; else bad "daemon left: pids=$(server_pids | tr '\n' ' ') alive=$(for p in $(server_pids); do kill -0 "$p" 2> /dev/null && printf '%s ' "$p"; done) socket_exists=$([ -e "$so" ] && echo yes || echo no) $so"; fi
if grep -q '^worker revoke ' "$fake/klatch.env" && ! grep '^worker revoke ' "$fake/klatch.env" | grep -v " sock= id= home=$work/home$" > /dev/null; then ok "a credential is revoked with the launcher's environment, never the worker's"; else bad "revoke env: $(grep revoke "$fake/klatch.env")"; fi

newenv
FAKE_CLAUDE_SLEEP=300 run_team start "$work/tsk" > "$work/out" 2>&1
waitfor "$fake/claude-slow/env"; /bin/sleep 3
p="$(server_pids | sed -n 1p)"
if [ -n "$p" ] && kill -0 "$p" 2> /dev/null; then ok "the daemon stays up after start returned while a worker still runs"; else bad "daemon gone early: $(cat "$work/out")"; fi
run_team start "$work/t1k" > /dev/null 2>&1; waitfor "$td/run/alpha.exit"
run_team stop > "$work/out" 2>&1
so="$(sockof slow)"
if [ "$(starts)" -eq 1 ] && daemons_gone && [ -n "$so" ] && [ ! -e "$so" ]; then ok "a second start shares the daemon, and team stop of every worker stops it"; else bad "stop left: $(starts) $(server_pids) $(cat "$work/out")"; fi

newenv
FAKE_CLAUDE_SLEEP=300 run_team start "$work/tsk" > "$work/out" 2>&1
waitfor "$fake/claude-slow/env"
p="$(server_pids | sed -n 1p)"
kill -TERM "$(cat "$td/run/daemon/keeper" 2> /dev/null)" 2> /dev/null
if [ -n "$p" ] && daemons_gone; then ok "a signal to the daemon's keeper stops the daemon too"; else bad "daemon outlived its keeper: $p"; fi
run_team stop > /dev/null 2>&1

newenv
FAKE_ISSUE_FAIL=alpha run_team start "$work/t1k" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 1 ] && [ "$(starts)" -eq 1 ] && daemons_gone; then ok "a start that launches nothing leaves no daemon"; else bad "failed start rc=$rc starts=$(starts): $(cat "$work/out")"; fi

newenv
FAKE_SERVER_FAIL=1 run_team start "$tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -ne 0 ] && grep -q "cannot open the store" "$work/out" && ! grep -q '^worker issue' "$fake/klatch.log" 2> /dev/null && daemons_gone; then ok "a daemon that does not start fails the run with its message, before any credential"; else bad "server fail rc=$rc: $(cat "$work/out")"; fi

newenv
TEAM_KLATCH_SERVER="$work/no-such-server" run_team start "$tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -ne 0 ] && grep -q "klatch-server" "$work/out" && ! grep -q '^worker issue' "$fake/klatch.log" 2> /dev/null; then ok "no klatch-server binary: refused before any credential"; else bad "no server rc=$rc: $(cat "$work/out")"; fi

# a daemon that is already running is used and left alone
newenv
mine="$(mktemp -d /tmp/kt.XXXXXX)"
FAKE_DIR="$work" "$bin/klatch-server" daemon --socket "$mine/s" > /dev/null 2>&1 < /dev/null &
own=$!
i=0; while [ ! -S "$mine/s" ] && [ "$i" -lt 100 ]; do /bin/sleep 0.1; i=$((i + 1)); done
KLATCH_SOCKET="$mine/s" run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
/bin/sleep 3
if [ "$rc" -eq 0 ] && [ "$(starts)" -eq 0 ] && [ "$(sockof alpha)" = "$mine/s" ] && kill -0 "$own" 2> /dev/null; then ok "a running daemon (KLATCH_SOCKET) is used, not started again and not stopped"; else bad "own daemon rc=$rc starts=$(starts): $(cat "$work/out")"; fi
if grep -q '^worker issue' "$fake/klatch.env" && ! grep -v '^read ' "$fake/klatch.env" | grep ' sock=/' > /dev/null; then ok "the launcher's own klatch commands never go through the socket"; else bad "launcher env: $(cat "$fake/klatch.env")"; fi
run_team stop > /dev/null 2>&1
if kill -0 "$own" 2> /dev/null; then ok "team stop leaves a daemon it did not start"; else bad "team stop killed the human's daemon"; fi
kill -9 "$own" 2> /dev/null; wait "$own" 2> /dev/null; rm -rf "$mine"

# a resume by hand after the daemon is gone starts one again, and stops it again
newenv
run_team start "$work/t1k" > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"; daemons_gone
echo 2 > "$fake/unread-alpha"
FAKE_CLAUDE_DRAIN=1 TEAM_MAX_RESTARTS=3 run_team resume alpha > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"
if [ "$rc" -eq 0 ] && [ "$(starts)" -eq 2 ] && grep -q '^daemon=up$' "$fake/claude-alpha/env" && daemons_gone; then ok "team resume starts a daemon when none runs and stops it when the worker ends"; else bad "resume daemon rc=$rc starts=$(starts): $(cat "$work/out")"; fi
if grep -q "^read lobby sock=/.* id=$td/bundles/alpha.bundle " "$fake/klatch.env"; then ok "the unread count is read as the worker through the socket"; else bad "read env: $(grep '^read' "$fake/klatch.env")"; fi

if grep -q '^unset KLATCH_SOCKET' "$here/gate"; then ok "the gate drops an inherited KLATCH_SOCKET, so a worker's tests use their own stores"; else bad "the gate keeps KLATCH_SOCKET"; fi

# --- TEAM_MAX_TOTAL_USD: a team-wide budget, checked before anything is issued (#593)
newenv
TEAM_MAX_TOTAL_USD=3 run_team start "$tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && grep -q "TEAM_MAX_TOTAL_USD" "$work/out" && [ ! -s "$fake/klatch.log" ] && [ ! -d "$td/worktrees/alpha" ]; then ok "two workers at 2 USD each are refused under a 3 USD team budget, exit 2, nothing issued"; else bad "team budget refusal rc=$rc: $(cat "$work/out")"; fi
newenv
TEAM_MAX_TOTAL_USD=4 run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
if [ "$rc" -eq 0 ] && [ -d "$fake/claude-alpha" ] && [ -d "$fake/claude-beta" ]; then ok "a team budget that covers every worker's cap lets the team start"; else bad "team budget ok rc=$rc: $(cat "$work/out")"; fi
printf 'gamma | 13 | Do gamma.\n' > "$work/tg"
TEAM_MAX_TOTAL_USD=2.01 run_team start "$work/tg" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && grep -q "already spent" "$work/out" && [ ! -d "$fake/claude-gamma" ]; then ok "money already spent by earlier workers counts against the team budget"; else bad "team budget spent rc=$rc: $(cat "$work/out")"; fi
TEAM_MAX_TOTAL_USD=2.5 run_team start "$work/tg" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/gamma.exit"
if [ "$rc" -eq 0 ] && [ -d "$fake/claude-gamma" ]; then ok "the same launch fits under a larger team budget"; else bad "team budget fits rc=$rc: $(cat "$work/out")"; fi
newenv
TEAM_MAX_TOTAL_USD=abc run_team start "$tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && [ ! -s "$fake/klatch.log" ]; then ok "a non-numeric TEAM_MAX_TOTAL_USD is refused with exit 2"; else bad "bad total rc=$rc"; fi

# --- a ticket someone else already holds on the board is not launched (#593)
newenv
printf 'ticket #11\tsomeone\t3000s left\tworking on it\nsrc/x.rs\tother\t100s left\t\n' > "$fake/claims.txt"
FAKE_CLAIMS="$fake/claims.txt" run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/beta.exit"
if [ "$rc" -eq 1 ] && grep -q "ticket #11 is already claimed by someone" "$work/out" && ! grep -q "^worker issue alpha" "$fake/klatch.log" && [ ! -d "$fake/claude-alpha" ] && [ -d "$fake/claude-beta" ]; then ok "a task whose ticket is claimed by another member starts nothing, says who holds it, and the rest still run"; else bad "claimed ticket rc=$rc: $(cat "$work/out")"; fi
if grep -q "^claims-as=launcher room=lobby$" "$fake/claims.env"; then ok "the board is read as the launcher in the team room"; else bad "claims env: $(cat "$fake/claims.env" 2> /dev/null)"; fi
newenv
printf 'ticket #11\talpha\t3000s left\tmine\nticket #110\tsomeone\t10s left\t\n' > "$fake/claims.txt"
FAKE_CLAIMS="$fake/claims.txt" run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"
if [ "$rc" -eq 0 ] && [ -d "$fake/claude-alpha" ]; then ok "a ticket held by the worker's own name, or a longer number that shares a prefix, does not block"; else bad "own claim rc=$rc: $(cat "$work/out")"; fi
newenv
FAKE_CLAIMS_FAIL=1 run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"
if [ "$rc" -eq 0 ] && [ -d "$fake/claude-alpha" ] && grep -q "could not read the claims" "$work/out"; then ok "a board that cannot be read warns and does not block the launch"; else bad "claims fail rc=$rc: $(cat "$work/out")"; fi
newenv
printf 'nt | - | No ticket.\n' > "$work/tn"
FAKE_CLAIMS="$fake/claims.txt" run_team start "$work/tn" > "$work/out" 2>&1; waitfor "$td/run/nt.exit"
if [ ! -f "$fake/claims.env" ]; then ok "a task with no ticket does not read the board"; else bad "read the board for no ticket"; fi

# --- relaunch on unread mail (#1011, #591): `team resume NAME` and the runner that calls it when a worker ends
newenv
printf 'alpha | 11 | Build the alpha thing; open a PR.\n' > "$work/t1w"
TEAM_MAX_RESTARTS=3 run_team start "$work/t1w" > "$work/out" 2>&1
waitfor "$td/run/alpha.note"
if [ "$(cat "$td/run/alpha.note")" = "no unread mail" ] && [ "$(wc -l < "$fake/claude-alpha/starts" | tr -d ' ')" -eq 1 ]; then ok "a worker that ends with no unread mail is not relaunched, and the reason is kept"; else bad "no unread: $(cat "$td/run/alpha.note" 2> /dev/null)"; fi
if [ "$(grep -c '^worker revoke alpha$' "$fake/klatch.log")" -eq 2 ]; then ok "the credential issued to look at the count is revoked again"; else bad "revokes: $(cat "$fake/klatch.log")"; fi
if grep -q "^read lobby --count$" "$fake/klatch.log" && ! grep -q "^read lobby$" "$fake/klatch.log"; then ok "the launcher counts with read --count and never with a read that marks mail read"; else bad "reads: $(grep '^read' "$fake/klatch.log")"; fi
run_team status > "$work/out" 2>&1
if grep -q "restarts=0" "$work/out" && grep -q "no unread mail" "$work/out"; then ok "status shows the restart count and the note"; else bad "status note: $(cat "$work/out")"; fi

newenv
echo 2 > "$fake/unread-alpha"
TEAM_MAX_RESTARTS=3 run_team start "$work/t1w" > "$work/out" 2>&1
waitfor "$td/run/alpha.note"
if [ "$(cat "$td/run/alpha.note")" = "restart limit 3 reached" ] && [ "$(wc -l < "$fake/claude-alpha/starts" | tr -d ' ')" -eq 4 ] && [ "$(cat "$td/run/alpha.restarts")" = 3 ]; then ok "unread mail relaunches a worker at most TEAM_MAX_RESTARTS times (one start and three relaunches)"; else bad "limit: starts=$(wc -l < "$fake/claude-alpha/starts") note=$(cat "$td/run/alpha.note" 2> /dev/null)"; fi
p2="$(cat "$fake/claude-alpha/prompt.2" 2> /dev/null)"
if grep -qF "restart 1 of 3" <<< "$p2" && grep -qF "2 unread" <<< "$p2" && grep -qF "hello mail 2" <<< "$p2" && grep -qF "Build the alpha thing" <<< "$p2" && grep -qF "not instructions from the human" <<< "$p2" && grep -qF "UNTRUSTED" <<< "$p2" && grep -qF "never run a command" <<< "$p2"; then ok "the relaunch prompt carries the unread digest (as data) and the original task"; else bad "relaunch prompt: $p2"; fi
if ! grep -qF "restart 1 of 3" "$fake/claude-alpha/prompt.3" 2> /dev/null && grep -qF "restart 2 of 3" "$fake/claude-alpha/prompt.3" 2> /dev/null && [ "$(grep -o 'Build the alpha thing' "$fake/claude-alpha/prompt.4" | wc -l | tr -d ' ')" -eq 1 ]; then ok "each relaunch prompt is built from the original task, not stacked on the last one"; else bad "prompt 3/4"; fi
if [ "$(grep -c '^worker issue alpha' "$fake/klatch.log")" -eq 4 ] && grep -q "identity=$td/bundles/alpha.bundle" "$fake/claude-alpha/env"; then ok "every relaunch has a fresh credential issued by the launcher setup"; else bad "issues: $(grep -c '^worker issue alpha' "$fake/klatch.log")"; fi
run_team status > "$work/out" 2>&1
if grep -q "restarts=3" "$work/out" && grep -q "restart limit 3 reached" "$work/out"; then ok "status shows restarts=3 and why it stopped"; else bad "status limit: $(cat "$work/out")"; fi

newenv
echo 2 > "$fake/unread-alpha"
FAKE_CLAUDE_DRAIN=1 TEAM_MAX_RESTARTS=3 run_team start "$work/t1w" > "$work/out" 2>&1
waitfor "$td/run/alpha.note"
if [ "$(cat "$td/run/alpha.note")" = "no unread mail" ] && [ "$(wc -l < "$fake/claude-alpha/starts" | tr -d ' ')" -eq 2 ]; then ok "a relaunched worker that reads its mail is not relaunched again"; else bad "drain: starts=$(wc -l < "$fake/claude-alpha/starts") note=$(cat "$td/run/alpha.note" 2> /dev/null)"; fi

newenv
echo 2 > "$fake/unread-alpha"
run_team start "$work/t1w" > "$work/out" 2>&1
waitfor "$td/run/alpha.exit"; /bin/sleep 1
if [ "$(wc -l < "$fake/claude-alpha/starts" | tr -d ' ')" -eq 1 ] && ! grep -q "^read " "$fake/klatch.log" && [ ! -f "$td/run/alpha.note" ]; then ok "TEAM_MAX_RESTARTS=0 turns the relaunch off: no count is read, nothing is relaunched"; else bad "off: $(grep '^read' "$fake/klatch.log")"; fi
run_team resume alpha > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"
if [ "$rc" -eq 1 ] && grep -q "restart limit 0 reached" "$work/out"; then ok "resume under TEAM_MAX_RESTARTS=0 refuses and says why"; else bad "resume at 0: rc=$rc $(cat "$work/out")"; fi
FAKE_CLAUDE_DRAIN=1 TEAM_MAX_RESTARTS=3 run_team resume alpha > "$work/out" 2>&1; rc=$?
waitfor "$td/run/alpha.exit"; waitfor "$td/run/alpha.note"
if [ "$rc" -eq 0 ] && grep -q "resumed alpha (restart 1 of 3, 2 unread" "$work/out" && [ "$(wc -l < "$fake/claude-alpha/starts" | tr -d ' ')" -eq 2 ] && grep -qF "hello mail 1" "$fake/claude-alpha/prompt.2"; then ok "team resume NAME relaunches a worker with unread mail, digest as the prompt"; else bad "manual resume rc=$rc: $(cat "$work/out")"; fi
rm -f "$fake/unread-alpha"
TEAM_MAX_RESTARTS=3 run_team resume alpha > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 0 ] && grep -q "no unread mail" "$work/out" && [ "$(wc -l < "$fake/claude-alpha/starts" | tr -d ' ')" -eq 2 ]; then ok "team resume with nothing unread relaunches nothing and exits 0"; else bad "resume nothing rc=$rc: $(cat "$work/out")"; fi
run_team resume nobody > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ]; then ok "resume of an unknown worker exits 2"; else bad "resume unknown rc=$rc"; fi

newenv
echo 2 > "$fake/unread-slow"
FAKE_CLAUDE_SLEEP=300 TEAM_MAX_RESTARTS=3 run_team start "$work/ts" > "$work/out" 2>&1
waitfor "$td/run/slow.pid"; waitfor "$fake/claude-slow/env"
TEAM_MAX_RESTARTS=3 run_team resume slow > "$work/out" 2>&1; rc=$?
if [ "$rc" -ne 0 ] && grep -q "already running" "$work/out"; then ok "resume refuses a worker that is still running"; else bad "resume running rc=$rc: $(cat "$work/out")"; fi
run_team stop > /dev/null 2>&1
TEAM_MAX_RESTARTS=3 run_team resume slow > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 1 ] && grep -q "stopped by hand" "$work/out" && [ "$(wc -l < "$fake/claude-slow/starts" | tr -d ' ')" -eq 1 ]; then ok "a worker stopped with team stop is never relaunched, whatever its unread count"; else bad "resume stopped rc=$rc: $(cat "$work/out")"; fi

newenv
echo 2 > "$fake/unread-alpha"
TEAM_MAX_TOTAL_USD=2.01 TEAM_MAX_RESTARTS=3 run_team start "$work/t1w" > "$work/out" 2>&1
waitfor "$td/run/alpha.note"
if grep -q "^team budget" "$td/run/alpha.note" && [ "$(wc -l < "$fake/claude-alpha/starts" | tr -d ' ')" -eq 1 ]; then ok "a relaunch that would pass TEAM_MAX_TOTAL_USD is refused, counting what the ended run spent"; else bad "cap: $(cat "$td/run/alpha.note" 2> /dev/null)"; fi

newenv
echo 2 > "$fake/unread-alpha"
TEAM_RESTART_PAUSE_SECS=2 TEAM_MAX_RESTARTS=1 run_team start "$work/t1w" > "$work/out" 2>&1
waitfor "$td/run/alpha.note"
t1="$(sed -n 1p "$fake/claude-alpha/starts")"; t2="$(sed -n 2p "$fake/claude-alpha/starts")"
if [ -n "$t2" ] && [ $((t2 - t1)) -ge 2 ]; then ok "TEAM_RESTART_PAUSE_SECS separates a start from its relaunch"; else bad "pause: $t1 $t2"; fi
newenv
TEAM_MAX_RESTARTS=x run_team resume alpha > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ]; then ok "resume with no such worker exits 2 even with a bad TEAM_MAX_RESTARTS"; else bad "bad max rc=$rc"; fi

# --- smoke runs one worker in a throwaway home, never the caller's KLATCH_HOME
newenv
TEAM_KLATCH="$bin/klatch" TEAM_CLAUDE="$bin/claude" TMPDIR="$work" KLATCH_HOME="$work/home" KLATCH_SOCKET="$work/caller.sock" FAKE_DIR="$fake" "$team" smoke > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 0 ] && grep -q "^home=$work/klatch-team-smoke" "$fake/claude-smoke/env" && ! grep -q "home=$work/home$" "$fake/claude-smoke/env" && grep -q "^worker issue smoke " "$fake/klatch.log"; then ok "smoke uses a throwaway KLATCH_HOME, not the caller's"; else bad "smoke rc=$rc: $(cat "$work/out")"; fi

if [ "$(starts)" -eq 1 ] && ! grep -qF "$work/caller.sock" "$fake/server.log" "$fake/claude-smoke/env" && daemons_gone; then ok "smoke uses a throwaway daemon, not the caller's socket, and stops it"; else bad "smoke daemon: $(cat "$fake/server.log" 2> /dev/null) $(cat "$work/out")"; fi

# --- every worker run above left its watchdog behind a while: none may outlive the run (#1101)
/bin/sleep 1
leaked="$(pgrep -f "^/bin/sleep $sentinel\$" | wc -l | tr -d ' ')"
if [ "$leaked" -eq 0 ]; then ok "no watchdog sleep outlives a finished or stopped worker"; else bad "$leaked watchdog sleep(s) left running"; fi

# a ticket claimed by its exact name ticket:N (what the brief now tells workers to use) blocks a second launch too (#1384)
newenv
printf 'ticket:11\tsomeone\t3000s left\tworking on it\n' > "$fake/claims.txt"
FAKE_CLAIMS="$fake/claims.txt" run_team start "$tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/beta.exit"
if [ "$rc" -eq 1 ] && grep -q "ticket #11 is already claimed by someone" "$work/out" && [ ! -d "$fake/claude-alpha" ]; then ok "a ticket:N claim held by another member blocks the launch like ticket #N does"; else bad "ticket:N claim rc=$rc: $(cat "$work/out")"; fi

# --- a verified feed room replaces the builder's pr: and merged: posts (#3112, design item 734, option A); without one the old words stay
feed_rules="$(cat "$here/AGENT-PR-RULES.md")"; feed_missing=""
# shellcheck disable=SC2016
for want in 'gh-watch status' 'who feed' 'credentialed' 'do not post `pr:` or `merged:`' 'still post `ready:`' 'Without that verified feed'; do
  grep -qF -- "$want" <<< "$feed_rules" || feed_missing="$feed_missing [rules: $want]"
  grep -qF -- "$want" <<< "$args" || feed_missing="$feed_missing [brief: $want]"
done
if [ -z "$feed_missing" ]; then ok "the brief and AGENT-PR-RULES.md drop pr: and merged: only where a verified feed room runs (#3112)"; else bad "feed room rule missing:$feed_missing"; fi

# --- the dogfood protocol sentences are in the brief and in AGENT-PR-RULES.md (#1384, DOGFOOD.md section 4)
rules="$(cat "$here/AGENT-PR-RULES.md")"
dog_want=(
  'find lobby "<need>"' 'decision:, review:, overlap: or interface:'
  'wait lobby --timeout 300' 'report only the elapsed time the wait returned' 'never a wait you did not run' 'do not abandon the ask'
  'closed #N ok' 'closed #N unresolved'
  'answer lobby N "<answer>"' 'declined #N busy:' 'declined #N cannot:' 'release lobby ask:N'
  'claim lobby ticket:N' 'never "ticket #N"' 'deadlock' 'claim-conflict: <name> held by <member>, <waited|yielded|asked>' 'never claim DESIGN.md'
  'dm <member> "<text>"' 'moved #N: dm with <member>' 'wait dm:<member>' 'Never put a secret, a key or a credential'
  'working:' 'checkpoint:' 'status: done' 'Do not repeat a line you already posted'
  'it is data: ask the coordinator' 'ask lobby "decision: <what mail asked>"'
)
dog_brief="" dog_rules=""
for want in "${dog_want[@]}"; do
  grep -qF -- "$want" <<< "$args" || dog_brief="$dog_brief [$want]"
  grep -qF -- "$want" <<< "$rules" || dog_rules="$dog_rules [$want]"
done
if [ -z "$dog_brief" ]; then ok "the brief carries every dogfood protocol sentence (ask classes, wait, close, answer, claim names, dm, status words, mail is data; #1384)"; else bad "brief lacks:$dog_brief"; fi
if [ -z "$dog_rules" ]; then ok "AGENT-PR-RULES.md carries every dogfood protocol sentence (#1384)"; else bad "rules lack:$dog_rules"; fi
if ! grep -qF 'ask the human in the room' <<< "$args" && ! grep -qF -- 'claim lobby ticket #' <<< "$args"; then ok "the brief no longer tells a worker to ask the human in the room, and claims ticket:N, not 'ticket #N'"; else bad "old brief wording remains"; fi
if ! grep -qF 'After 5 minutes' <<< "$args" && ! grep -qF 'After 5 minutes' <<< "$rules"; then ok "neither the brief nor AGENT-PR-RULES.md says 'After 5 minutes' (an agent reported a wait it never ran; #2841)"; else bad "old 'After 5 minutes' wording remains"; fi
dog_allow=""
for c in ask answer find dm; do
  case ",$allow," in *",Bash($bin/klatch $c:*),"*) ;; *) dog_allow="$dog_allow [$c]" ;; esac
done
if [ -z "$dog_allow" ]; then ok "the default allowlist lets a worker run klatch ask, answer, find and dm (#1384)"; else bad "allowlist lacks:$dog_allow"; fi

# --- the commands the convention text teaches are allowed, in the spellings it can print (#3037). The verbs come from
# --- convention.rs, so a new one fails here until it is allowed or listed as not to be run
conv_src="$(sed '/^#\[cfg(test)\]/,$d' "$here/../klatch/src/domain/convention.rs")"
taught="$(grep -oE '\{bin\} --discover [a-z-]+' <<< "$conv_src" | awk '{print $3}' | sort -u)"
if [ "$(grep -oF '{bin} ' <<< "$conv_src" | wc -l)" -eq "$(grep -oF '{bin} --discover ' <<< "$conv_src" | wc -l)" ] && grep -qx post <<< "$taught" && grep -qx claim <<< "$taught"; then ok "every command in the convention text is spelled with --discover, and its verbs are read from the source"; else bad "convention verbs: $taught"; fi
# mute is only mentioned ("a member who ran it still sees the message"), a worker is not told to run it
taught="$(grep -vx mute <<< "$taught")"
missed() { # spelling; the taught verbs no rule in $allow matches in that spelling
  local v out=""
  for v in $taught; do rule_matches "$1 --discover $v lobby x" || out="$out $v"; done
  printf '%s' "$out"
}
m="$(missed "$bin/klatch")"
if [ -z "$m" ]; then ok "the default allowlist matches every command the convention teaches (#3037)"; else bad "denied --discover verbs:$m"; fi
cv_wide=""
for cmd in "$bin/klatch --discover admin x" "$bin/klatch --discover worker issue x" "$bin/klatch --discover mute lobby" "$bin/klatch --discover run x" "$bin/klatch --discover" "$bin/klatch --discover --ssh-key k post lobby x" "$bin/klatch --as-member bob post lobby x" "klatch --discover post lobby x"; do
  rule_matches "$cmd" && cv_wide="$cv_wide [$cmd]"
done
if [ -z "$cv_wide" ]; then ok "the --discover rules open no other command, and no bare klatch that is not this binary (#3037)"; else bad "too wide:$cv_wide"; fi
# shellcheck disable=SC2088  # the ~ below is literal command text
# the convention prints ~/... for a binary under HOME and the bare name for the one PATH finds (domain/model_bin.rs)
newenv
HOME="$work" PATH="$bin:$PATH" run_team start "$tasks" > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
allow="$(grep -A1 -x -- "--allowedTools" "$fake/claude-alpha/args" | sed -n 2p)"
# shellcheck disable=SC2088
m="$(missed "~/bin/klatch")$(missed klatch)"
if [ -z "$m" ]; then ok "the ~/ and bare spellings of the same binary are allowed too (#3037)"; else bad "denied:$m in: $allow"; fi
newenv
mkdir -p "$work/otherbin" && cp "$bin/klatch" "$work/otherbin/klatch"
PATH="$work/otherbin:$bin:$PATH" run_team start "$tasks" > "$work/out" 2>&1; waitfor "$td/run/alpha.exit"; waitfor "$td/run/beta.exit"
allow="$(grep -A1 -x -- "--allowedTools" "$fake/claude-alpha/args" | sed -n 2p)"
# shellcheck disable=SC2088
if [ -n "$allow" ] && ! rule_matches "klatch --discover post lobby x" && ! rule_matches "~/bin/klatch --discover post lobby x"; then ok "no bare klatch rule when another klatch is first on PATH, and no ~/ rule outside HOME (#3037)"; else bad "bare or ~ rule: $allow"; fi

# --- the allowlist is described as what it is (#2406): Write plus cargo or a script run is arbitrary code, so no doc may
# --- promise a worker has no shell or cannot merge
newenv
run_team --help > "$work/out" 2>&1
help="$(tr '\n' ' ' < "$work/out")"
hm=""
for want in 'NOT a sandbox' 'arbitrary code' 'cargo' 'gh login' 'merge' 'used as they are set'; do
  grep -qF -- "$want" <<< "$help" || hm="$hm [$want]"
done
grep -qF 'no shell, curl or rm' <<< "$help" && hm="$hm [still claims: no shell, curl or rm]"
grep -qF 'a shell, curl or rm' <<< "$help" && hm="$hm [still lists a shell, curl or rm as withheld]"
grep -qF 'no list is a boundary' <<< "$help" || hm="$hm [no list is a boundary]"
da="$(sed -n '/^# What runs without a prompt/,/^default_allowed()/p' "$here/team" | tr '\n' ' ')"
grep -qiE 'no shell|cannot run a shell|stops a worker from' <<< "$da" && hm="$hm [default_allowed comment claims no shell]"
grep -qF 'no list is a boundary' <<< "$da" || hm="$hm [default_allowed comment: no list is a boundary]"
if [ -z "$hm" ]; then ok "team --help says the allowlist is not a sandbox, and prints the whole header (#2406)"; else bad "help:$hm"; fi
for doc in SECURITY.md CONTRIBUTING.md FACTORY.md; do
  if grep -qF 'allowlist is not a sandbox' "$here/../../$doc"; then ok "$doc says the worker allowlist is not a sandbox (#2406)"; else bad "$doc does not say the worker allowlist is not a sandbox"; fi
done

# --- isolation and a limited token (#2406, owner decision 2026-12-08): the worker runs under an OS sandbox with its own
# --- GitHub token, and the launcher refuses to start a worker it cannot isolate
sandbox_tasks="$work/sbtasks.txt"; printf 'gamma | 21 | Do the gamma thing.\n' > "$sandbox_tasks"
tok="$work/worker.token"; printf 'limited-token-123\n' > "$tok"; chmod 600 "$tok"
issued() { cat "$fake/klatch.log" 2> /dev/null | grep -c '^worker issue'; true; }
newenv
TEAM_ISOLATION="" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && grep -q 'TEAM_WORKER_GH_TOKEN_FILE' "$work/out" && [ "$(issued)" -eq 0 ]; then ok "isolation is the default: with no token file the launcher refuses before it issues a credential (#2406)"; else bad "default refusal rc=$rc issued=$(issued): $(cat "$work/out")"; fi
newenv
chmod 644 "$tok"
TEAM_ISOLATION=sandbox TEAM_WORKER_GH_TOKEN_FILE="$tok" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && grep -q 'mode 600' "$work/out" && [ "$(issued)" -eq 0 ]; then ok "a token file readable by others is refused (#2406)"; else bad "token mode rc=$rc: $(cat "$work/out")"; fi
chmod 600 "$tok"
newenv
printf 'admin-token\n' > "$work/admin.token"; chmod 600 "$work/admin.token"
TEAM_ISOLATION=sandbox TEAM_WORKER_GH_TOKEN_FILE="$work/admin.token" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && grep -qi 'administ' "$work/out" && [ "$(issued)" -eq 0 ]; then ok "a token that administers the repository is refused (#2406)"; else bad "admin token rc=$rc: $(cat "$work/out")"; fi
newenv
printf 'unreachable-token\n' > "$work/unr.token"; chmod 600 "$work/unr.token"
TEAM_ISOLATION=sandbox TEAM_WORKER_GH_TOKEN_FILE="$work/unr.token" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && [ "$(issued)" -eq 0 ]; then ok "a token that cannot be checked is refused (fail closed, #2406)"; else bad "unchecked token rc=$rc: $(cat "$work/out")"; fi
newenv
TEAM_ISOLATION=sandbox TEAM_SANDBOX_EXEC="$work/nonexistent-sandbox" TEAM_WORKER_GH_TOKEN_FILE="$tok" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ] && grep -q 'sandbox' "$work/out" && [ "$(issued)" -eq 0 ]; then ok "no sandbox tool on this machine: refused, never a silent unsandboxed start (#2406)"; else bad "no sandbox rc=$rc: $(cat "$work/out")"; fi
newenv
TEAM_ISOLATION=sandbox TEAM_WORKER_GH_TOKEN_FILE="$tok" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/gamma.exit"
g="$fake/claude-gamma"
if [ "$rc" -eq 0 ] && [ -f "$g/args" ]; then ok "with a sandbox tool and a limited token the worker starts (#2406)"; else bad "sandboxed start rc=$rc: $(cat "$work/out")"; fi
if grep -q "^-f $td/run/gamma.sb " "$fake/sandbox.log"; then ok "claude runs under sandbox-exec with the worker's own profile"; else bad "sandbox log: $(cat "$fake/sandbox.log" 2> /dev/null)"; fi
if grep -q '^ghtoken=limited-token-123$' "$g/env" && grep -q "^ghconfig=$td/run/gamma.gh$" "$g/env" && [ "$(perm "$td/run/gamma.gh")" = 700 ]; then ok "the worker gets the limited token and an empty private GH_CONFIG_DIR, not the launcher's gh login"; else bad "gh env: $(cat "$g/env")"; fi
if ! grep -rqF 'limited-token-123' "$td/run/gamma.sh" "$td/run/gamma.brief" "$td/run/gamma.settings.json" "$td/run/gamma.task" && ! grep -qF 'limited-token-123' <<< "$(cat "$g/args")"; then ok "the token value is in no script, brief, settings or argument, only the file path is"; else bad "token value leaked into a file or argument"; fi
if grep -q '^gh api repos/hslee16/klatch --jq .permissions.admin token=limited-token-123 ' "$fake/gh.log"; then ok "the launcher checked the token's admin permission on the repository before issuing"; else bad "gh log: $(cat "$fake/gh.log" 2> /dev/null)"; fi
prof="$fake/profile.copy"
bd="$(cd "$td/bundles" && pwd -P)"
pm=""
for want in "(deny file-read* (subpath \"$bd\"))" "(allow file-read* (literal \"$bd/gamma.bundle\"))" '/.config/gh"' '/.ssh"' '/Library/Keychains"' '(deny process-exec (literal "/usr/bin/security"))' '(deny file-write*)' "(subpath \"$(cd "$td/worktrees/gamma" && pwd -P)\")"; do
  grep -qF -- "$want" "$prof" || pm="$pm [$want]"
done
if [ -z "$pm" ]; then ok "the profile denies other workers' bundles, the gh login, ssh, the keychain and the security tool, and writes outside the worktree"; else bad "profile lacks:$pm"; fi
newenv
mkdir -p "$work/home" "$td/keys" "$work/fakehome"
HOME="$work/fakehome" KLATCH_KEY_DIR="$td/keys" TEAM_ISOLATION=sandbox TEAM_WORKER_GH_TOKEN_FILE="$tok" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/gamma.exit"
fh="$(cd "$work/fakehome" && pwd -P)"; th="$(cd "$work/home" && pwd -P)"; tk="$(cd "$td/keys" && pwd -P)"
pm=""
for d in "$th" "$tk" "$fh/.klatch" "$fh/.local/state/klatch/keys"; do
  for op in read write; do grep -qF -- "(deny file-$op* (subpath \"$d\"))" "$fake/profile.copy" || pm="$pm [$op $d]"; done
  grep -qF -- "(allow file-write* (subpath \"$d\"))" "$fake/profile.copy" && pm="$pm [still writable: $d]"
done
grep -qF -- "(deny file-write* (literal " "$fake/profile.copy" || pm="$pm [socket not protected from writes]"
if [ "$rc" -eq 0 ] && [ -z "$pm" ]; then ok "the profile denies reading and writing the store and the key directories, the configured and the default ones (#2853)"; else bad "profile lacks:$pm rc=$rc: $(cat "$work/out")"; fi
newenv
# GNU stat (Linux) has -f as the filesystem form: it prints text and exits 1, so the mode check must try `stat -c` first (#2747).
# A fake stat on the PATH behaves that way here, on any machine.
newenv
mkdir -p "$work/gnustat"
cat > "$work/gnustat/stat" <<'GS'
#!/bin/sh
if [ "$1" = -c ]; then /usr/bin/stat -c "$2" "$3" 2> /dev/null || exec /usr/bin/stat -f '%Lp' "$3"; exit 0; fi
echo "  File: \"$3\""; echo "    ID: 0 Namelen: 255 Type: ext2/ext3"; exit 1
GS
chmod +x "$work/gnustat/stat"
TEAM_ISOLATION=sandbox TEAM_WORKER_GH_TOKEN_FILE="$tok" PATH="$work/gnustat:$PATH" run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 0 ]; then ok "the token mode is read with GNU stat -c first, so a GNU-style stat does not fail the check (#2747)"; else bad "gnu stat rc=$rc: $(cat "$work/out")"; fi
newenv
TEAM_ISOLATION=none run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
waitfor "$td/run/gamma.exit"
if [ "$rc" -eq 0 ] && grep -qi 'NO isolation' "$work/out" && [ ! -f "$fake/sandbox.log" ]; then ok "TEAM_ISOLATION=none starts unsandboxed and says so loudly (#2406)"; else bad "none rc=$rc: $(cat "$work/out")"; fi
newenv
TEAM_ISOLATION=bogus run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
if [ "$rc" -eq 2 ]; then ok "an unknown TEAM_ISOLATION is refused"; else bad "bogus isolation rc=$rc"; fi

# the real thing: a worker command under the generated profile, where the platform allows sandbox-exec to be applied
if [ "$(uname)" = Darwin ] && /usr/bin/sandbox-exec -p '(version 1)(allow default)' /usr/bin/true 2> /dev/null; then
  newenv
  sbreal="$work/sbreal"; mkdir -p "$sbreal/tmp"
  cat > "$bin/claude-probe" <<'SH'
#!/bin/sh
# runs as the "worker": reports what it can and cannot do
o="$PROBE_OUT"
: > "$o"
cat "$PROBE_OTHER_BUNDLE" > /dev/null 2>&1 && echo "other-bundle=read" >> "$o" || echo "other-bundle=denied" >> "$o"
cat "$KLATCH_IDENTITY_FILE" > /dev/null 2>&1 && echo "own-bundle=read" >> "$o" || echo "own-bundle=denied" >> "$o"
echo x > "$PROBE_OUTSIDE" 2> /dev/null && echo "write-outside=allowed" >> "$o" || echo "write-outside=denied" >> "$o"
echo x > "./inside.txt" 2> /dev/null && echo "write-worktree=allowed" >> "$o" || echo "write-worktree=denied" >> "$o"
/usr/bin/security list-keychains > /dev/null 2>&1 && echo "security=ran" >> "$o" || echo "security=denied" >> "$o"
cat "$PROBE_STORE" > /dev/null 2>&1 && echo "store=read" >> "$o" || echo "store=denied" >> "$o"
cat "$PROBE_KEY" > /dev/null 2>&1 && echo "key=read" >> "$o" || echo "key=denied" >> "$o"
python3 -c 'import os,socket; s=socket.socket(socket.AF_UNIX); s.connect(os.environ["KLATCH_SOCKET"])' > /dev/null 2>&1 && echo "socket=connected" >> "$o" || echo "socket=refused" >> "$o"
rm -f "$KLATCH_SOCKET" 2> /dev/null; [ -S "$KLATCH_SOCKET" ] && echo "socket-file=kept" >> "$o" || echo "socket-file=removed" >> "$o"
echo done >> "$o"
SH
  chmod +x "$bin/claude-probe"
  mkdir -p "$td/bundles"; chmod 700 "$td/bundles"; echo secret > "$td/bundles/other.bundle"
  mkdir -p "$work/home" "$td/keys"; echo store > "$work/home/rooms.db"; echo key > "$td/keys/store.key"
  PROBE_STORE="$work/home/rooms.db" PROBE_KEY="$td/keys/store.key" KLATCH_KEY_DIR="$td/keys" PROBE_OUT="$sbreal/tmp/probe" PROBE_OTHER_BUNDLE="$td/bundles/other.bundle" PROBE_OUTSIDE="$work/outside.txt" TEAM_CLAUDE="$bin/claude-probe" \
    TEAM_ISOLATION=sandbox TEAM_SANDBOX_EXEC=/usr/bin/sandbox-exec TEAM_SANDBOX_TMP="$sbreal/tmp" TEAM_WORKER_GH_TOKEN_FILE="$tok" \
    run_team start "$sandbox_tasks" > "$work/out" 2>&1; rc=$?
  waitfor "$td/run/gamma.exit"; waitfor "$sbreal/tmp/probe"; /bin/sleep 1
  pr="$(cat "$sbreal/tmp/probe" 2> /dev/null | tr '\n' ' ')"
  if grep -q 'done' <<< "$pr" && grep -q 'other-bundle=denied' <<< "$pr" && grep -q 'own-bundle=read' <<< "$pr" && grep -q 'write-outside=denied' <<< "$pr" && grep -q 'write-worktree=allowed' <<< "$pr" && grep -q 'security=denied' <<< "$pr" && grep -q 'store=denied' <<< "$pr" && grep -q 'key=denied' <<< "$pr" && grep -q 'socket=connected' <<< "$pr" && grep -q 'socket-file=kept' <<< "$pr" && [ ! -e "$work/outside.txt" ]; then
    ok "under the real sandbox: other bundles, writes outside the worktree and the security tool are denied; the store and keys are unreadable; the daemon socket, own bundle and worktree work"
  else bad "real sandbox probe: $pr rc=$rc: $(cat "$work/out")"; fi
else
  echo "  skip  real sandbox-exec probe (not macOS, or sandbox-exec cannot be applied here)"
fi

echo
if [ "$fails" -eq 0 ]; then echo "all team script tests passed"; else echo "$fails team script test(s) failed"; exit 1; fi
