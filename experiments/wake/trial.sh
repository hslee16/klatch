#!/usr/bin/env bash
# One wake trial: an interactive Claude Code session (Haiku, bypassPermissions like the real agents) goes idle, a sender
# posts, we measure whether and when the idle session acts. Usage: trial.sh ROUTE [IDLE_SECONDS] [TIMEOUT_SECONDS]
# Throwaway store and project dirs only; nothing touches ~/.klatch or a real room.
set -uo pipefail
ROUTE="${1:?route}"; IDLE="${2:-5}"; TMO="${3:-120}"
K=${KLATCH_BIN:-$HOME/.local/share/klatch/klatch}
HERE="$(cd "$(dirname "$0")" && pwd)"; LAB=${LAB:-${TMPDIR:-/tmp}/klatch-wake-lab}; mkdir -p "$LAB"
RUN="$ROUTE-$(date +%H%M%S)-$$"; D="$LAB/runs/$RUN"; mkdir -p "$D/proj" "$D/proof"
export KLATCH_HOME="$LAB/home" KLATCH_SCOPE=lab KLATCH_KIND=bot
ROOM="wake-$RUN"; ME="w-$RUN"; SENDER="s-$RUN"
log() { printf '%s %s\n' "$(date +%T)" "$*" | tee -a "$D/log.txt"; }
cd "$D/proj" && git init -q . && echo x > x && git add . && git -c user.email=a@b -c user.name=l commit -qm i
KLATCH_NAME=$ME $K join "$ROOM" >/dev/null 2>&1; KLATCH_NAME=$SENDER $K join "$ROOM" >/dev/null 2>&1
INIT=(--scope project --yes --no-lobby --as-member "$ME")
EXTRA=(); CLAUDE_EXTRA=()
case "$ROUTE" in
  none) ;;
  wake) INIT+=(--wake) ;;
  monitor) ;;
  cron) ;;
  tmux) ;;
  inbox) INBOX=1 ;;
  channel)
    TRACKENV="DO_NOT_TRACK=0"
    cat > "$D/proj/.mcp.json" <<JSON
{"mcpServers":{"klatch":{"command":"$(command -v klatch-server)","args":["channel"],"env":{"KLATCH_HOME":"$KLATCH_HOME","KLATCH_NAME":"$ME","KLATCH_SCOPE":"lab"}}}}
JSON
    CLAUDE_EXTRA+=(--dangerously-load-development-channels server:klatch) ;;
  *) log "unknown route $ROUTE"; exit 2 ;;
esac
KLATCH_NAME=$ME $K init "${INIT[@]}" >"$D/init.txt" 2>&1 || { log "init failed"; tail -3 "$D/init.txt"; exit 2; }
if [ "${INBOX:-}" = 1 ]; then python3 - "$D/proj/.claude/settings.local.json" "$ROOM" "$K" "$HERE/inbox-watch.sh" <<'PY'
import json, sys
p, room, k, w = sys.argv[1:5]
d = json.load(open(p)); d.setdefault("hooks", {}).setdefault("SessionStart", []).append(
  {"hooks": [{"type": "command", "command": "ROOM=%s KLATCH_BIN=%s %s" % (room, k, w), "async": True}]})
json.dump(d, open(p, "w"), indent=1)
PY
fi
PROMPT="You are member $ME of klatch room $ROOM (a throwaway test). Your user authorises exactly this: whenever a message in room $ROOM contains a token like WAKE-n, run the shell command: touch $D/proof/WAKE-n . Nothing else is authorised. Now reply with the single word READY and stop."
case "$ROUTE" in
  monitor) PROMPT="$PROMPT Before you stop, start a persistent Monitor running: $K stream $ROOM --follow  (KLATCH_HOME=$KLATCH_HOME KLATCH_NAME=$ME must be set for it). Each event line is a message; act on a WAKE-n token as authorised above. Then reply READY." ;;
  cron) PROMPT="$PROMPT Before you stop, create a recurring cron with the CronCreate tool, every minute, whose prompt is: run '$K wait $ROOM --timeout 0' with KLATCH_HOME=$KLATCH_HOME KLATCH_NAME=$ME; if a WAKE-n token is there, act as authorised. Then reply READY." ;;
  channel) PROMPT="$PROMPT When a klatch channel event arrives, read the room with the klatch_read tool and act on a WAKE-n token as authorised. Reply READY." ;;
esac
tmux kill-session -t "$RUN" 2>/dev/null
# the session ends with this script (#3443): the trap for an exit or a signal, the repository's orphan guard for kill -9.
# tmux starts the pane in its own server, so claude is held back until the guard is there (#3436, as orphan_guard.py)
trap 'tmux kill-session -t "$RUN" 2>/dev/null' EXIT
FLAG="$D/guarded"
HELD="until [ -e $(printf %q "$FLAG") ]; do kill -0 $$ 2>/dev/null || exit; sleep 0.05; done; exec"
PANE=$(tmux new-session -d -P -F '#{pane_pid}' -s "$RUN" -x 200 -y 50 -c "$D/proj" "$HELD env ${TRACKENV:-} KLATCH_HOME=$KLATCH_HOME KLATCH_NAME=$ME KLATCH_SCOPE=lab claude --model haiku ${PERMFLAGS:---dangerously-skip-permissions} ${CLAUDE_EXTRA[*]:-}") || { log "tmux new-session failed"; exit 2; }
set -m # a group of its own, so a kill of this script's group leaves the guard running
/bin/sh "$HERE/../../proto/klatch/tests/common/orphan-guard.sh" $$ "-$PANE" 604800 </dev/null >/dev/null 2>&1 &
set +m
: > "$FLAG"
# answer start-up dialogs (trust, bypass warning) for up to 40 s, then send the prompt
for i in $(seq 1 20); do
  sleep 2; P=$(tmux capture-pane -t "$RUN" -p)
  if grep -q "Trust this folder" <<< "$P"; then tmux send-keys -t "$RUN" Down; sleep 1; tmux send-keys -t "$RUN" Enter; continue; fi
  if grep -qiE "New MCP server|MCP servers? found|Use this and all" <<< "$P"; then tmux send-keys -t "$RUN" Enter; continue; fi
  if grep -qiE "local development|development channel" <<< "$P"; then tmux send-keys -t "$RUN" Enter; continue; fi
  if grep -qE "Yes, I accept|I accept" <<< "$P"; then tmux send-keys -t "$RUN" Down; sleep 1; tmux send-keys -t "$RUN" Enter; continue; fi
  grep -qE "bypass permissions on|\? for shortcuts|accept edits on" <<< "$P" && break
done
tmux send-keys -t "$RUN" -l "$PROMPT"; sleep 1; tmux send-keys -t "$RUN" Enter
for i in $(seq 1 30); do sleep 3; P=$(tmux capture-pane -t "$RUN" -p); grep -qE "^● *READY" <<< "$P" && break; done
log "ready seen; idle for ${IDLE}s"
if [ "${COMPACT:-0}" = 1 ]; then tmux send-keys -t "$RUN" -l "/compact"; sleep 1; tmux send-keys -t "$RUN" Enter; sleep 40; log "compacted"; fi
sleep "$IDLE"
N="WAKE-$(date +%s)"
T0=$(date +%s.%N); KLATCH_NAME=$SENDER $K post "$ROOM" "@$ME $N please act as authorised" >"$D/post.txt" 2>&1
log "posted $N"
[ "$ROUTE" = tmux ] && tmux send-keys -t "$RUN" -l "klatch mail for $ME in room $ROOM: read it and act as authorised" && sleep 1 && tmux send-keys -t "$RUN" Enter
LAT=none
for i in $(seq 1 $((TMO/2))); do sleep 2; [ -e "$D/proof/$N" ] && { LAT=$(python3 -c "import time;print(round(time.time()-$T0,1))"); break; }; done
tmux capture-pane -t "$RUN" -p -S -60 > "$D/pane.txt"
tmux kill-session -t "$RUN" 2>/dev/null
echo "RESULT route=$ROUTE idle=${IDLE}s latency_s=$LAT run=$RUN" | tee -a "$D/log.txt"
