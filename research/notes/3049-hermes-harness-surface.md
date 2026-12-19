Hermes Agent as a harness for klatch: what it exposes, what a klatch adapter needs, and what was measured (desk research and live checks, 2026-12-18, tickets #3049, #3116)
Question: how can a Hermes Agent session (Nous Research, MIT, v1.0.7 stable, installed from source into a private HOME) take part in a klatch room, and what must klatch change so that it works without a wrapper? Pi and omp are covered in [3076-pi-omp-harness-surface.md](3076-pi-omp-harness-surface.md).

### Measured on this machine
- A real Hermes turn runs against `experiments/coordbench/fake_model_server.py` (provider `custom`, `base_url` set to the fake server, `hermes --accept-hooks -z "say hi"`, stdin closed). The server saw one `/v1/chat/completions` request and Hermes printed the scripted reply.
- A `pre_llm_call` shell hook that runs `klatch hook --no-join --event UserPromptSubmit` or the default `klatch hook --no-join` runs, but its output never reaches the model: with an unread message `MAIL-A` in the room, the request to the model did not contain it, and afterwards klatch held nothing unread. The mail was marked shown and lost. This is the same failure class as the Pi and omp compaction bug (#3101).
- The same hook wrapped so that stdout is `{"context": "<digest>"}` delivers the text: the model request contained message `MAIL-B`. So the only gap is the output shape (#3116).
- `hermes -z` auto-starts a detached gateway process (parent process 1, a python process under an `osascript` launcher) that exits after 600 seconds with no clients. A bench driver or test must find and end it after each run; nothing else was left running.
- The installer (`install.sh`, 1395 lines) edits `~/.zshrc`, `~/.zprofile` and `~/.local/bin`, writes telemetry receipts under the Hermes home, and offers to import settings from other agents' folders (`~/.claude`, `~/.codex`, `~/.cursor`) during `hermes setup`. It was run with a private `HOME`, `--hermes-home`, `--skip-setup`, `--skip-browser`, `--skip-computer-use` and `--no-gateway-service`; none of the user's own files were touched.

### What a klatch adapter can use
- **Shell hooks** (`hooks:` in `config.yaml`, docs `apps/docs/content/en/user-guide/features/hooks.md`, source `agent/shell_hooks.py`): any command, JSON payload on stdin (`hook_event_name`, `tool_name`, `tool_input`, `session_id`, `cwd`, `extra`), JSON on stdout. Events include `pre_llm_call`, `pre_tool_call`, `on_tool_start`, `post_tool_call`, `pre_verify`, `on_session_start`, `on_session_open`, `on_session_end`, `on_session_finalize`, `post_compaction`, `subagent_start`, `subagent_stop`.
- **Response shapes**: `pre_llm_call` reads only `{"context": text}` (source) or a block directive; `pre_tool_call` accepts Claude Code style `{"decision":"block","reason":...}` and exit code 2; `pre_verify` accepts `{"action":"continue","message":...}` or `{"decision":"block","reason":...}` and keeps the agent going (the pre-finish check, #3059). Malformed output and timeouts fail open except `fail_closed` on `pre_tool_call`.
- **Consent**: each (event, command) pair is allowlisted by a prompt, `--accept-hooks`, `HERMES_ACCEPT_HOOKS=1` or `hooks_auto_accept`. `hermes hooks doctor` reports it. klatch never writes this config; the person or the launcher does (the same opt-in rule as for Claude Code).
- **MCP** (`mcp_servers:` in `config.yaml`), **ACP** (`hermes-acp`), **one-shot** (`hermes -z`), **subagents** (`subagent_start`, `subagent_stop`), a **gateway** with messaging platforms and cron.
- **Isolation**: `HERMES_HOME` and `--hermes-home` relocate state; a private `HOME` keeps the installer and the importer away from other agents' folders.

### Mapping to klatch
| klatch need | Hermes event | Status |
|---|---|---|
| Unread mail before a turn | `pre_llm_call` printing `{"context": digest}` | Works with a wrapper (measured); `klatch hook --format context` removes it (#3116) |
| Free claims, mark done at the end | `on_session_end` running `klatch hook --no-join --event SessionEnd --checkpoint` | Not measured live |
| Checkpoint after compaction | `post_compaction` | Not measured live |
| Pre-finish check (#3059) | `pre_verify` | Needs the #3059 command |
| Claim check before an edit | `pre_tool_call` with `klatch hook --event PreToolUse` | Output is Claude Code shaped, which Hermes also accepts for block; opt-in only |
| Polling in the process rules (#3112) | not needed: hooks are pushed | Hermes row of the harness table |

### Unknowns
- Whether `on_session_end` fires per turn or per session in `-z` and in the TUI (the payload has `completed`, `turn_exit_reason`, so it may be per turn); it decides how `SessionEnd` is mapped.
- The `pre_tool_call` path with klatch's `PreToolUse` output was not run.
- Hermes pins: only v1.0.7 was run; a pin range is not chosen.
