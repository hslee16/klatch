Agent teams and subagents re-checked against the live Claude Code docs (2026-12-05, ticket #1463)
Audit item 1 of #1463: re-fetch the current documentation and record what a team can do natively today, and whether agent teams run under `claude -p`. Fetched on 2026-12-05 with a plain HTTP fetch of each page (no model call, no key, no spend). Quotes are verbatim from the fetched text; anything not on those pages is marked not verified.

### Sources fetched

- https://code.claude.com/docs/en/agent-teams (fetched 2026-12-05)
- https://code.claude.com/docs/en/sub-agents (fetched 2026-12-05)
- https://code.claude.com/docs/en/headless (fetched 2026-12-05; indexed, not quoted below)
- https://code.claude.com/docs/en/cross-session-messaging (linked from both pages; not re-fetched today, SPEC section 2.2 already cites it for B1)

### Agent teams under -p: still no

Section "Enable agent teams" of the agent-teams page: "Spawning teammates also requires an interactive session. In non-interactive mode with the `-p` flag, including Agent SDK sessions, Claude doesn't spawn teammates, and a subagent that Claude names runs as an ordinary subagent even with agent teams enabled." So the 2026-11-23 finding stands: an agent-teams arm cannot be driven by the harness, whose agents are all `claude -p` sessions (SPEC 2.1). Other facts from the same page, for the record:

- Agent teams are "experimental and disabled by default", enabled with `CLAUDE_CODE_EXPERIMENTAL_AGENT_TEAMS=1` (environment or settings.json `env`).
- One session is the lead; teammates "work independently, each in its own context window, and communicate directly with each other". They share a task list (pending, in progress, completed, with dependencies); "Task claiming uses file locking to prevent race conditions".
- Limitations section: one team per session; no nested teams; no `/resume` of in-process teammates; "Task status can lag"; shutdown can be slow.
- The page itself points to lighter options: subagents "work within a single session, and with cross-session messaging Claude can pass findings between the sessions you run yourself". The second is B1.

### Subagents (the orchestrator pattern) under -p

From the sub-agents page:

- "When subagents complete, their results return to your main conversation. Running many subagents that each return detailed results can consume significant context, and each subagent spends tokens of its own while it runs." The same page says that work that "needs to keep running in parallel or won't fit in one context window" belongs in separate sessions that pass findings between them (B1's shape).
- Section "Let subagents spawn their own subagents": "By default, a subagent can spawn subagents of its own, up to three layers below the main conversation." and, for `claude -p` and the Agent SDK, "the spawning subagent waits only for a foreground nested subagent. A background nested subagent reports to your main conversation if it outlasts the spawning subagent." The limit is set with `CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH`.
- Section "Restrict which subagents can be spawned": a main thread started with `claude --agent` can spawn subagents with the Agent tool; "In version 2.1.63, the Task tool was renamed to Agent." The `Agent(agent_type)` allowlist applies only to `claude --agent`.
- Forks: "A fork is a subagent that inherits the entire conversation so far"; a fork spawned through the Agent tool "can pass `isolation: \"worktree\"` so the fork's file edits are written to a separate git worktree".
- The orchestrator therefore does run under `-p` (subagents are not interactive-only). Not verified: that the Agent tool is on by default in a `-p` session started with a restricted `--allowedTools` list; the stream-json shape of subagent events (whether subagent tool calls appear in the parent stream and how they are attributed); per-subagent turn and spend caps (the documented flags `--max-turns` and `--max-budget-usd` are per session).

### Cross-session messaging (B1) is unchanged by these pages

Both pages say separate sessions can pass findings to each other with cross-session messaging, which is what B1 already uses. Nothing fetched today changes the B1 definition.

### What a team can do natively today, in one list

1. Separate sessions with `SendMessage` and `ListAgents` (needs Claude Code 2.1.248 or later; SPEC 2.2, documented in cross-session-messaging.md). Works under `-p`. This is B1.
2. One session with subagents through the Agent tool, up to three layers deep, results returned to the caller. Works under `-p` (stated for nested subagents; the top level is the same mechanism). Not an N-sessions shape. This is the orchestrator candidate, arm B3 (owner naming of 2026-12-05: git-only is B2, orchestrator is B3).
3. Agent teams with a shared task list and direct teammate messaging. Interactive sessions only. Not runnable by the harness.
4. Plain git and shell, which every arm has. This is the drafted B2 text.

### Gaps

Not verified: Claude Code version numbers of the pinned build against the three features above (the harness records `claude_code_version` per run and nothing has run); the depth limit's behaviour with `--allowedTools`; the stream shape of subagent events. Each needs a real session, so each waits for budget approval and is not done here.
