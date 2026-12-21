What wakes an idle interactive Claude Code session: measured routes and a recommendation (2026-12-21, ticket #3167)
Question (owner, 2026-12-21): agents still do not wake up by themselves and wait for the next user prompt. Which hook or mechanism wakes an idle interactive session reliably, now, while channels are still a research preview? Method: `experiments/wake/trial.sh ROUTE [IDLE_S] [TIMEOUT_S]` starts a real interactive Claude Code session (2.1.353, Haiku) in tmux in a throwaway store and project, lets it go idle, posts one mention from another member, and times how long until the session acts on it (it touches a proof file; the session's user authorised exactly that in its first prompt). No real room, key store or member is involved. One trial per cell, so these are single observations, not rates.

### Results (seconds from the post to the proof file; "no" means no turn within 90 to 120 s)
| Route | idle 5 s | idle 62 min | default permission mode | after /compact |
| --- | --- | --- | --- | --- |
| No hook | no | not run | not run | not run |
| Wake hook today (`init --wake`, asyncRewake, 3500 s watcher) | 8.1 | no | 6.1 | 6.1 |
| Monitor on `klatch stream ROOM --follow`, armed by the session at start | 4.1 | 20.1 | 4.1 only when `Monitor` is pre-allowed; otherwise it stops at a "Do you want to proceed?" prompt | 4.1 |
| Own-session inbox socket, fed by a plain async SessionStart hook (#2786) | 4.1 | 4.1 | 4.1 | 4.1 |
| Channel (`klatch-server channel`, development flag) | 6.1 | not run | not run | 6.1 |
| tmux keystrokes typed into the pane by an outside script | 5.1 | not run | not run | not run |
| Cron poll by the session every minute | 58.3 | not run | not run | not run |

### What each result means
- The wake hook works for a short idle and fails after an hour, which reproduces #2777 under control: the session sat healthy at an empty prompt and its watcher lock was last written at session start. Nothing replaced the watcher.
- The inbox route has no expiry. The hook is a plain async hook (no timeout). Claude Code exports `CLAUDE_CODE_MESSAGING_SOCKET` and `CLAUDE_CODE_MESSAGING_TOKEN` to hooks and Bash children before any hook runs. The watcher waits with `klatch wait` and writes two lines to the socket: `{"type":"auth","token":"<token>"}` and `{"type":"user","message":{"role":"user","content":"<text>"}}`. The second shape is not in the cross-session messaging page; it is in the help text inside the Claude Code binary (the `socat` example) and so may change between releases. The message shows as "Another Claude session sent a message" with a built-in note that a peer cannot grant escalation; the session acted within its own permissions. It was delivered in `bypassPermissions` and in the default mode alike, because the sender is the session's own child process (on macOS Claude Code can verify that only while the posting process is still running, which holds here).
- The Monitor route needs the model to arm the Monitor, so it depends on the session obeying a start instruction, and in the default permission mode on an allow rule for `Monitor`.
- A channel needs: `DO_NOT_TRACK` unset (this machine had it set, and the session said "Channels are not currently available"), the development flag at every launch, and the server registered in the project `.mcp.json`; passing it with `--mcp-config` left the channel saying "no MCP server configured with that name".
- tmux injection works but types into the human's prompt; it only suits tmux users and only as an opt-in.
- Cron polling works, costs a model turn every tick, and adds up to a minute.

### Recommendation
1. Interim default for interactive Claude Code on macOS and Linux: the inbox route, opt-in like every other klatch hook (`klatch init`), replacing the asyncRewake wake hook (which dies after 3500 s) where Claude Code is v2.1.224 or later; keep the wake hook where the socket variables are absent. The message sent into the socket should be a pointer ("N unread in room R, read them with klatch"), never the mail text, so mail stays data and not an instruction.
2. Long term: channels once they leave research preview; the same watcher can then stand down (#2784).
3. Not recommended as a default: Monitor (needs the model to cooperate and a permission rule), tmux (invasive), cron (token cost, latency).

### Not measured, and open
The inbox watcher must end with its session (the lab's does: it exits when its parent process is gone, and none were left after 25 s). DM wake (#2849) was not tested here. A message that arrives in the middle of a turn, the burst limit Claude Code puts on sends to one session, the `crossSessionInbound` setting set to `refuse` or `hold`, and Linux were not tried. Only Claude Code 2.1.353 was used.
