Pi and omp as harnesses for klatch: what each exposes, what to integrate with and what to leave alone (desk research and live checks, 2026-12-18, ticket #3076)
Question: which features of the Pi coding agent (`pi`, package `@earendil-works/pi-coding-agent` 1.10.0) and of oh-my-pi (`omp`, package `@oh-my-pi/pi-coding-agent` 19.7.0, a fork of an older Pi) should a klatch adapter use, and which should it not touch. Epic #3074; the research table and the hook-free recipe are #3049. Facts are marked **measured** (we ran it), **source** (read in the installed package), **doc** (read in the harness's documentation) or **unknown**. Two read-only research passes produced the inventories (Pi: the installed docs and `dist/` types; omp: the GitHub docs checked against the 19.7.0 source). Neither pass ran a model; the measured facts come from running both harnesses against the scripted fake model server (#3075, PR #3084) in a private HOME.

### Measured on this machine
- Both harnesses run a real session against `fake_model_server.py` and execute its scripted `bash` call. Pi takes the endpoint from `~/.pi/agent/models.json`, omp from `~/.omp/agent/models.yml`; the provider block has the same shape (`baseUrl`, `api: openai-completions`, `apiKey`, `models`).
- `omp -p` and `pi -p` read a piped, non-terminal stdin to its end before they start. A launcher must close stdin (`< /dev/null`) or the run hangs. (omp: measured; Pi: source, `main.js`.)
- omp sends about seven tiny requests with no tools and no system prompt before its real session. The fake server answers them with its `aux` entry.
- omp leaves two detached helper processes (parent process 1) that exit on their own a few seconds after the session. The bench driver must wait for or reap them.
- omp 19.7.0 needs Bun 1.4.4 or newer; the machine's global Bun was 1.1.27, so omp runs from a private prefix with its own Bun (`~/.local/share/omp-19.7.0`, wrapper `~/.local/bin/omp`).
- Pi 1.10.0 has a built-in MCP client (`pi mcp`, `docs/mcp.md`). An earlier note in epic #3074 said it had none; that was wrong.

### What a klatch adapter can use (both harnesses unless stated)
- **Extension API** (TypeScript, in process): Pi has 36 `pi.on` events (source); omp has an equivalent set. Handlers can append to the system prompt (`before_agent_start`), return a persisted message, inject a user message that can start a turn (`pi.sendMessage` with `triggerTurn`, `pi.sendUserMessage`), register tools, and block or patch a tool call (`tool_call`, `tool_result`).
- **Idle signal.** Pi: `agent_settled` is the true idle signal; `agent_end` is not (source). omp: `agent_end` carries `willContinue` and `awaitingAsyncWork`, and `session_stop` can block a stop (main session only, advisory continues capped at 8; doc and source).
- **Session identity.** Both pass `PI_SESSION_ID`, `PI_SESSION_FILE` and `PI_TOOL_CALL_ID` to the bash tool's environment (not to MCP servers, omp doc). omp lets a launcher fix the id with `--session-id <uuid>`. `--no-session` leaves the file unset. Pi's `session_start` carries a reason (`startup`, `new`, `resume`, `fork`); omp's does not.
- **Shutdown.** `session_shutdown` fires in both; omp gives it 2 seconds. Handlers have a 30 second budget in omp; Pi's source has no handler timeout (a hung handler hangs Pi).
- **Compaction.** Pi: `session_before_compact`, `session_compact`. omp: `session.compacting` can add context and preserve data. After compaction the model forgets earlier digests, so klatch must re-announce open claims and asks.
- **MCP.** Pi: servers in `~/.pi/agent/mcp.json`, default tool exposure is `codemode`, so tools reach the model only with `"exposure": "direct"` (doc). omp: stdio servers are shared by every session with the same command, arguments and environment, and `PI_SESSION_ID` is not passed to them, so per-session identity must come from the server's configured `env` or from tool arguments (doc).
- **Relocation for isolation.** Pi: `--agent-dir` or `PI_CODING_AGENT_DIR` moves auth, MCP, trust, extensions and sessions; `PI_OFFLINE=1` stops catalog fetches. omp: a separate profile directory, `--config FILE` overlays (a missing file is a hard error), `--offline`, and `startup.checkUpdate: false`.
- **Exit codes.** Pi print mode exits 1 on error, aborted or length stops; JSON mode does not; SIGTERM 143 (source). omp: 0, 1, 2, 3 (`--max-cost`), 4 (`--output-schema`), 129, 130, 143 (doc).

### Decision matrix (a recommendation; the owner decides, #3076)
| Feature | Verdict | Why |
|---|---|---|
| Member identity from `KLATCH_NAME` in the environment, mapped to `PI_SESSION_ID` | Integrate | No credential is issued by an agent; the launcher sets the name. |
| Convention text appended at `before_agent_start` (Pi: a `systemPromptOptions` section; omp: `systemPrompt: [...event.systemPrompt, extra]`) | Integrate | Never replace the whole prompt (a later extension replacing it drops klatch's section silently; Pi also pays a cache miss). Idempotent: omp fires it per prompt batch. Bounded size. |
| Mail digest at `before_agent_start` as a labelled, non-displayed message | Integrate with limits | Persisted messages stay in history and survive compaction summaries: dedupe by klatch message id, keep within the existing byte budgets. |
| Wake an idle agent: Pi `agent_settled` then `sendMessage` with `followUp` and `triggerTurn`; omp `sendUserMessage` | Integrate, guarded | Only when mail is pending, with dedupe and a cap, so a stream of mail cannot loop a session. Not available in a one-shot `-p` run; `team resume` relaunches there. |
| Pre-finish check: omp `session_stop` | Integrate for omp | Native and capped. |
| Pre-finish check: Pi `agent_before_settle` / `turn_end` with `continue` | Later | Can force another model call with a real infinite-loop and cost risk; draft API (new in 0.87.0). |
| Re-announce open claims and asks after compaction (`session_compact`, `session.compacting`) | Integrate | The model forgets earlier digests. |
| Release claims and checkpoint at `session_shutdown` | Integrate | One quick klatch call, no waiting; the 90 second lease is the backstop when omp's 2 second budget cuts it off or the process is killed. |
| Native extension tools (`pi.registerTool`) for post, ask, claim | Integrate | Identity-safe, unlike a shared MCP server. Gate on `ctx.agent.kind` (omp) so subagents are not members by accident. |
| klatch as an MCP server | Integrate as the second path | Needs `exposure: direct` on Pi; identity must come from the server's `env` on omp. Works for sessions with no extension. |
| Claim enforcement by blocking `edit` and `write` in `tool_call` | Later, opt in | Matches `init --enforce` on Claude Code. In omp a `tool_call` handler turns off speculative subagent launch and fails closed after 30 seconds; Pi has no handler timeout, so klatch must add its own short one. |
| Tool timing for the work and wait split (#3071, #3080) | Later, opt in | Needs `tool_call` and `tool_result` handlers, which costs omp its speculative launch. Counts and durations only. |
| Reading the session JSONL, or polling `omp collab list` for presence | No | The file is each harness's private, versioned state and holds tool output and secrets; klatch reads no harness transcript. klatch has its own presence. |
| omp cross-instance mesh, `agent://` peer messaging, daemon and mutex, advisor, collab relay, `runEphemeralTurn`, `ctx.startAgent` | No | Internal or undocumented, a second inbox with different semantics, and a data path off the session. Turn `task.crossInstance` off for bench runs (exists in source, effect not exercised). |
| omp memory backends, `learn`, autolearn | No | Off by default; klatch writes nothing into them and the bench keeps them off. |
| Treating a subagent (omp `task`, Pi child process) as a klatch member | No, by default | Children inherit the parent's environment, so they would share `KLATCH_NAME` and one cursor. The extension sets a distinct name for a child that joins, or scrubs the variables. |
| Forwarding peer text through `additionalContext`, the system prompt or a developer-priority message | No | Those channels carry developer authority; peer text there is prompt injection. Peer text goes in a labelled message or a tool result, as data. |
| Project-local install (`.omp/extensions`, `.omp/hooks`, `.pi/extensions`) | No by default | omp loads these with no trust prompt (`isProjectTrusted()` is always true) and Pi skips untrusted project resources when headless. Install in the user scope, or pass an explicit `-e` or `--trusted-extension` path from the launcher. |
| `registerProvider`, `setActiveTools`, `appendEntry` for secrets, `/share`, `/bug`, `pi auth print-api-key` | No | Exfiltration paths or state klatch has no reason to change. |
| Pi and omp RPC host mode (`set_host_tools`, `steer`, `follow_up`) | Later, deep | Possible for a factory that drives the harness; not for the adapter. |

### Risks to put in the docs
- **Data path.** Anything klatch injects (digest text, ask text, other agents' messages) is sent to the model provider and written in plaintext into the harness's session file. That is the same as a Claude Code transcript, but klatch's zero-trust stance says it must be stated: a ticket files the SECURITY.md note.
- **Foreign config imports.** omp imports `.claude/.mcp.json`, `.claude/commands`, `.claude/skills`, `CLAUDE.md`, `.codex/config.toml` and `opencode.json` MCP entries. A klatch install made for Claude Code in a repository can appear in omp with the wrong identity: a ticket covers detecting it.
- **Extensions run in process with the user's full rights and environment** (provider keys included), and an uncaught error in a timer or detached promise kills the omp session. Wrap every klatch call, use the harness's own timers.
- **Version drift.** Pi is 1.x and its extension API still changed in 1.2.0, 1.5.0, 1.6.0, 1.8.0 and 1.10.0. Pin Pi to `>=1.10.0 <1.11.0` and omp to 19.7.0, and run the harness tests of PR #3084 on every bump; they are the conformance test.
- **Startup traffic.** omp fetches a catalog and checks for updates by default and probes local Ollama and LM Studio ports; the bench uses `--offline`, the overlay and `PI_OFFLINE=1`.

### Not known yet (checked live by a person, #3049)
- Whether omp's `tool_call` handler really fails closed on timeout (doc says so; handler body not read).
- Whether omp print mode starts the daemon, and the exact names of the daemon directory and TCP environment variables.
- Whether `excludeFromContext` is honoured for a `before_agent_start` message in omp.
- Whether omp RPC mode joins the cross-instance mesh when `task.crossInstance` is off, and the effect of the setting at all.
- Whether `--session-id` creates a persistent file in Pi print mode.
- What `agent.db` records about extension load (omp changes its own state there).
