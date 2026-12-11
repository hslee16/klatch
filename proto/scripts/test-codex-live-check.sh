#!/usr/bin/env bash
# Tests for proto/scripts/codex-live-check (#883). No Codex, no login, no model, no network: klatch is a FAKE that writes
# a hooks.json and records the environment it was given; "codex" on the PATH logs every call (a symlink to the shell named codex stands in for a Codex process). HOME is a
# temp directory with a decoy ~/.codex and ~/.klatch, so a touch of "live" state would show. With KLATCH_REAL_BIN set to
# a real klatch binary, one more test runs the real `init --codex`, a real SessionStart hook under a process named
# `codex`, and the collection (off by default: it needs a build).
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
tool="${CODEXKIT_TEST_TOOL:-$here/codex-live-check}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-codexkit-test.XXXXXX")"
work="$(cd "$work" && pwd -P)"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

fakehome="$work/home"; mkdir -p "$fakehome/.codex" "$fakehome/.klatch"
echo 'decoy-login' > "$fakehome/.codex/auth.json"
echo 'decoy-store' > "$fakehome/.klatch/rooms.db"
before="$(cd "$fakehome" && find . -type f -exec cksum {} + | sort)"

bin="$work/bin"; mkdir -p "$bin"
cat > "$bin/klatch" <<'SH'
#!/bin/sh
# a fake klatch: logs its environment, writes a hooks.json for `init --codex --yes`, answers `who`
echo "klatch $* | HOME=$HOME CODEX_HOME=$CODEX_HOME KLATCH_HOME=$KLATCH_HOME KLATCH_KEY_DIR=$KLATCH_KEY_DIR NAME=${KLATCH_NAME:-}" >> "$FAKE_LOG"
case "$1" in
  --version) echo "klatch 0.0.0-fake" ;;
  init) mkdir -p "$CODEX_HOME"
        printf '{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"%s --codex hook --event SessionStart"}]}],"UserPromptSubmit":[{"hooks":[{"type":"command","command":"%s --codex hook --event UserPromptSubmit"}]}]}}\n' "$0" "$0" > "$CODEX_HOME/hooks.json" ;;
  who) echo "codex-tmp  last seen 0s ago  harness: codex  dir: $HOME/project" ;;
esac
SH
chmod +x "$bin/klatch"
cat > "$bin/codex" <<'SH'
#!/bin/sh
echo "codex $*" >> "$FAKE_LOG"
case "$1" in --version) echo "codex-cli 0.0.0-fake" ;; *) echo "MODEL CALL" >> "$FAKE_LOG" ;; esac
SH
chmod +x "$bin/codex"
export FAKE_LOG="$work/log"; : > "$FAKE_LOG"

run() { env HOME="$fakehome" TMPDIR="$work" PATH="$bin:$PATH" KLATCH_BIN="$bin/klatch" "$tool" "$@"; }

# 1. it refuses live state
for target in "$fakehome" "$fakehome/.codex" "$fakehome/.klatch" "$fakehome/.codex/sub" "$fakehome/.klatch/x/y" /; do
  if run prepare "$target" > "$work/out" 2>&1; then bad "prepare accepted $target"; elif grep -q "refusing" "$work/out"; then ok "prepare refuses $target"; else bad "prepare $target failed without a refusal: $(cat "$work/out")"; fi
done
if env HOME="$fakehome" CODEX_HOME="$work/live-codex" TMPDIR="$work" KLATCH_BIN="$bin/klatch" "$tool" prepare "$work/live-codex/kit" > "$work/out" 2>&1; then bad "prepare accepted a DIR inside the environment's CODEX_HOME"; else ok "prepare refuses a DIR inside the CODEX_HOME of the environment"; fi
ln -s "$fakehome/.codex" "$work/link"
if run prepare "$work/link/kit" > "$work/out" 2>&1; then bad "prepare followed a symlink into ~/.codex"; else ok "prepare refuses a path that reaches ~/.codex through a symlink"; fi
if run collect "$fakehome" > "$work/out" 2>&1; then bad "collect accepted the home directory"; else ok "collect refuses the home directory"; fi
if run collect "$work/nothing" > "$work/out" 2>&1; then bad "collect accepted a missing directory"; else ok "collect refuses a missing directory"; fi
if [ ! -s "$work/log" ]; then ok "a refusal calls neither klatch nor codex"; else bad "a refusal ran something: $(cat "$work/log")"; fi

# 2. prepare
kit="$work/kit"
if run prepare "$kit" > "$work/prep.out" 2>&1; then ok "prepare succeeds"; else bad "prepare: $(cat "$work/prep.out")"; fi
for d in codex-home klatch-home keys rec project home; do [ -d "$kit/$d" ] || bad "no $d in the kit"; done
if grep -q "init --codex --yes" "$work/log" && grep -q "HOME=$work/kit/home CODEX_HOME=$work/kit/codex-home KLATCH_HOME=$work/kit/klatch-home KLATCH_KEY_DIR=$work/kit/keys" "$work/log"; then ok "klatch init --codex ran with every directory inside the kit"; else bad "init environment: $(cat "$work/log")"; fi
if [ "$(grep -c "init" "$work/log")" = 1 ] && ! grep -q "$fakehome/.codex\|$fakehome/.klatch" "$work/log"; then ok "no klatch call names the real ~/.codex or ~/.klatch"; else bad "klatch touched live state: $(cat "$work/log")"; fi
if ! grep -q "MODEL CALL" "$work/log" && grep -q "^codex --version" "$work/log" && [ "$(grep -c '^codex ' "$work/log")" = 1 ]; then ok "codex is only asked for --version, never run on a prompt"; else bad "codex calls: $(grep '^codex' "$work/log")"; fi
if python3 -I - "$kit" <<'PY'
import json, sys
kit = sys.argv[1]
d = json.load(open(kit + "/codex-home/hooks.json"))["hooks"]
for ev in ("SessionStart", "UserPromptSubmit"):
    cmds = [h["command"] for g in d[ev] for h in g["hooks"]]
    assert len(cmds) == 2, cmds
    assert cmds[0].startswith("/usr/bin/env HOME=" + kit + "/home KLATCH_HOME=" + kit + "/klatch-home KLATCH_KEY_DIR=" + kit + "/keys "), cmds
    assert cmds[0].endswith("--codex hook --event " + ev), cmds
    assert cmds[1] == kit + "/recorder.sh " + ev, cmds
PY
then ok "hooks.json keeps klatch's hooks (pinned to the kit) and adds the recorder for SessionStart and UserPromptSubmit"; else bad "hooks.json shape"; fi
for needle in "$kit/run" "codex login" "/hooks" "codex exec" "collect"; do
  grep -qF -e "$needle" "$work/prep.out" || bad "the printed steps lack: $needle"
done
ok "the printed steps name run, login, /hooks, exec and collect"
if grep -q "CODEX_HOME='$kit/codex-home'" "$kit/run" && [ -x "$kit/run" ]; then ok "the run wrapper pins CODEX_HOME to the kit"; else bad "run wrapper: $(cat "$kit/run")"; fi
if ! grep -rq "auth.json\|decoy-login" "$kit"; then ok "no login is copied into the kit"; else bad "a login leaked into the kit"; fi

# 3. the recorder, run inside a process whose program is named codex
payload='{"session_id":"11111111-2222-3333-4444-555555555555","cwd":"/tmp","hook_event_name":"SessionStart","source":"startup","secret_field":"x"}'
ln -sf /bin/sh "$work/codex"
printf '%s' "$payload" > "$work/payload.json"
env CODEX_THREAD_ID=11111111-2222-3333-4444-555555555555 CODEX_OTHER=abc KLATCH_HOME="$kit/klatch-home" OPENAI_API_KEY=sk-live-should-never-be-recorded-123456 \
  "$work/codex" -c "sh -c '$kit/recorder.sh SessionStart' < '$work/payload.json'" > /dev/null 2>&1
rec="$(find "$kit/rec" -name "SessionStart-*.txt" | sed -n 1p)"
if [ -n "$rec" ]; then ok "the recorder wrote a file for the hook"; else bad "recorder wrote nothing"; fi
if grep -q "CODEX_THREAD_ID=11111111-2222-3333-4444-555555555555" "$rec" && grep -q "session_id=11111111-2222-3333-4444-555555555555" "$rec" && grep -q "source=startup" "$rec" && grep -q "keys=cwd,hook_event_name,secret_field,session_id,source" "$rec"; then ok "it records CODEX_THREAD_ID, the stdin session id and source, and the stdin keys"; else bad "recorder content: $(cat "$rec")"; fi
if grep -Eq "^[0-9]+ [0-9]+ [0-9]+ .*codex \|" "$rec" && grep -q "klatch_home_set=yes" "$rec"; then ok "it records the exact comm= name of the codex ancestor and that KLATCH_HOME reached the hook"; else bad "ancestors: $(cat "$rec")"; fi
if ! grep -q "OPENAI_API_KEY\|sk-live" "$rec"; then ok "it never records the environment beyond CODEX_*"; else bad "recorder leaked the environment"; fi

# 3b. the printed steps (#2297)
if grep -q "codex exec --skip-git-repo-check 'reply with the single word ok'" "$work/prep.out" && grep -q "codex exec resume --skip-git-repo-check --last" "$work/prep.out"; then ok "the printed exec and exec resume commands carry --skip-git-repo-check"; else bad "exec flags: $(cat "$work/prep.out")"; fi
if grep -qi "wait for the interactive process to exit" "$work/prep.out" && grep -q "active writer" "$work/prep.out"; then ok "the steps say to wait for the interactive process to exit before exec resume"; else bad "no wait note"; fi
if grep -qi "choose Skip" "$work/prep.out" && grep -q "npm install -g @openai/codex" "$work/prep.out"; then ok "the steps warn to skip Codex's update prompt"; else bad "no update prompt warning"; fi
if grep -q "CODEX_THREAD_ID is not in the hook environment" "$work/prep.out"; then ok "the notes say CODEX_THREAD_ID is absent from hooks"; else bad "no CODEX_THREAD_ID note"; fi
if grep -q "klatch names a hook's session by its session_id" "$work/prep.out" && ! grep -q "whether the adapter relies on session_id" "$work/prep.out"; then ok "the notes say what the adapter does with a hook's session_id"; else bad "stale session_id note: $(grep -A3 'CODEX_THREAD_ID is not' "$work/prep.out")"; fi

# 4. collect: redaction, and only the named files
mkdir -p "$kit/klatch-home/harness/codex"
printf '{"pid":4242,"sessionId":"11111111-2222-3333-4444-555555555555","cwd":"%s/project"}\n' "$fakehome" > "$kit/klatch-home/harness/codex/4242.json"
cat > "$kit/rec/UserPromptSubmit-9.txt" <<EOF
event=UserPromptSubmit pid=9 ppid=8
0 9 8 sh | $fakehome/.local/bin/thing --token=abc123secret
1 8 7 codex | codex exec --api-key sk-abcdefghijklmnopqrstuvwx
Authorization: Bearer abcdef.ghijkl
blob=QUJDREVGR0hJSktMTU5PUFFSU1RVVldYWVphYmNkZWZnaGlqa2xtbm9wcXJzdHV2
thread=11111111-2222-3333-4444-555555555555
jwt=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r_wW1gFWFOEjXk
EOF
echo 'live-secret-login' > "$kit/codex-home/auth.json"
echo 'key-bytes' > "$kit/keys/store-abc.key"
echo 'not for the ticket' > "$kit/klatch-home/rooms.db"
if run collect "$kit" > "$work/coll.out" 2>&1; then ok "collect succeeds"; else bad "collect: $(cat "$work/coll.out")"; fi
att="$kit/attach"
listing="$(cd "$att" && find . -type f | sed 's|^\./||' | sort | tr '\n' ' ')"
case "$listing" in
  "env.txt hooks.json klatch-who-lobby.txt recorded-hook-SessionStart-"*".txt recorded-hook-UserPromptSubmit-9.txt registry-4242.json ") ok "attach holds exactly the recorded hooks, registry record, who, env and hooks.json: $listing" ;;
  *) bad "attach listing: $listing" ;;
esac
if ! grep -rq "live-secret-login\|key-bytes\|not for the ticket" "$att"; then ok "the login, the key file and the store are never collected"; else bad "a private file was collected"; fi
if ! grep -rqF "$fakehome" "$att" && ! grep -rqF "$kit" "$att"; then ok "the home directory and the kit directory are redacted from every file"; else bad "a path survived: $(grep -rnF -e "$fakehome" -e "$kit" "$att" | head -3)"; fi
red="$att/recorded-hook-UserPromptSubmit-9.txt"
if ! grep -q "abc123secret\|sk-abcdefghijklmnopqrstuvwx\|abcdef.ghijkl\|QUJDREVGR0hJ\|eyJhbGci" "$red"; then ok "tokens, bearer values, long blobs and JWTs are redacted"; else bad "a token survived: $(cat "$red")"; fi
if grep -q "thread=11111111-2222-3333-4444-555555555555" "$red" && grep -q "1 8 7 codex" "$red"; then ok "thread ids and process names survive the redaction"; else bad "redaction was too greedy: $(cat "$red")"; fi
if grep -q "<HOME>\|<KIT>" "$att/registry-4242.json" && grep -q "11111111-2222-3333-4444-555555555555" "$att/registry-4242.json"; then ok "the registry record is kept with its paths redacted"; else bad "registry copy: $(cat "$att/registry-4242.json")"; fi
if grep -q "who --as-member codex-kit-observer lobby" "$work/log" && grep -q "harness: codex" "$att/klatch-who-lobby.txt"; then ok "klatch who output is collected (run inside the kit)"; else bad "who: $(cat "$att/klatch-who-lobby.txt")"; fi
if grep -q "^Collected into" "$work/coll.out" && grep -q "registry-4242.json" "$work/coll.out"; then ok "collect prints what it took"; else bad "collect output: $(cat "$work/coll.out")"; fi

# 5. nothing real was touched, no model was called
after="$(cd "$fakehome" && find . -type f -exec cksum {} + | sort)"
if [ "$before" = "$after" ] && [ "$(find "$fakehome/.codex" "$fakehome/.klatch" -type f | wc -l | tr -d ' ')" = 2 ]; then ok "the decoy ~/.codex and ~/.klatch are byte for byte unchanged"; else bad "live state changed"; fi
if ! grep -q "MODEL CALL" "$work/log"; then ok "no model call anywhere"; else bad "a model call was made"; fi

# 6. optional: the real binary, a real SessionStart hook under a process named codex
if [ -n "${KLATCH_REAL_BIN:-}" ]; then
  rk="$work/realkit"
  env HOME="$fakehome" TMPDIR="$work" KLATCH_BIN="$KLATCH_REAL_BIN" "$tool" prepare "$rk" > "$work/real.out" 2>&1 || bad "real prepare: $(cat "$work/real.out")"
  python3 -I - "$rk" "$work/real-hooks.sh" <<'PY'
import json, sys
kit, out = sys.argv[1:]
d = json.load(open(kit + "/codex-home/hooks.json"))["hooks"]["SessionStart"]
payload = json.dumps({"session_id": "22222222-3333-4444-5555-666666666666", "cwd": "/tmp", "hook_event_name": "SessionStart", "source": "startup"})
open(out, "w").write("\n".join("printf '%s' '" + payload + "' | sh -c " + json.dumps(h["command"]) for g in d for h in g["hooks"]) + "\n")
PY
  ln -sf /bin/sh "$work/codex"
  env CODEX_THREAD_ID=22222222-3333-4444-5555-666666666666 "$work/codex" "$work/real-hooks.sh" > /dev/null 2>&1
  if ls "$rk"/klatch-home/harness/codex/*.json > /dev/null 2>&1; then ok "real klatch: the SessionStart hook wrote a registry record under the kit"; else bad "real klatch wrote no registry record"; fi
  run_real() { env HOME="$fakehome" TMPDIR="$work" KLATCH_BIN="$KLATCH_REAL_BIN" "$tool" "$@"; }
  run_real collect "$rk" > "$work/real-coll.out" 2>&1 || bad "real collect: $(cat "$work/real-coll.out")"
  if [ -s "$rk/attach/klatch-who-lobby.txt" ] && ls "$rk"/attach/recorded-hook-SessionStart-*.txt > /dev/null 2>&1; then ok "real klatch: who output and the recorded hook are collected"; else bad "real collect: $(cat "$work/real-coll.out")"; fi
  after2="$(cd "$fakehome" && find . -type f -exec cksum {} + | sort)"
  if [ "$before" = "$after2" ]; then ok "real klatch: the decoy live state is unchanged"; else bad "real klatch touched live state"; fi
fi

echo
if [ "$fails" -eq 0 ]; then echo "codex-live-check tests passed"; else echo "$fails test(s) FAILED"; exit 1; fi
