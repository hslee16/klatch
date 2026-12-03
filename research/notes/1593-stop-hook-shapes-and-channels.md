Stop hook background_tasks and session_crons entry shapes, and which hook channel reaches the model (2026-12-03, ticket #1593)

Method. Claude Code 2.1.335, `claude -p --model haiku` (resolved to claude-haiku-5-5), a throwaway settings file registering only a Stop hook that wrote its stdin to a file, an isolated HOME and KLATCH_HOME in a temp dir, the API key passed through the environment to one command. Tiny prompts, about ten sessions, total spend under 0.03 USD (the cap was 0.30).

### Entry shape inside background_tasks

Every entry has `id`, `type`, `status`, `description`. Observed `type` values and the extra keys:

- `shell` (a Bash tool call with run_in_background): `id` (short alphanumeric, `b` prefix), `type`, `status` ("running"), `description`, `command` (the command line).
- `monitor` (the Monitor tool): `id` (`b` prefix), `type`, `status`, `description`, `command`.
- `subagent` (a background Agent call): `id` (`a` prefix plus hex), `type`, `status`, `description`, `agent_type` (for example "general-purpose"), no `command`.

Example (ids and text redacted): `{"id":"ID1","type":"shell","status":"running","description":"D","command":"sleep 60"}`.

There is no `kind` key. Only running entries are listed: a finished task was gone from the next Stop input, and the list was `[]` when nothing ran. The field that tells the kind is `type`, and the #1344 mapping already reads it (`subagent` lands under agent). `command` is present for shell and monitor entries, so a hook could tell a lone `klatch wait` from an until-grep loop (#1600 item 1), at the cost of reading a command line (the warning today never echoes task text).

### Entry shape inside session_crons

`{"id":"ID","schedule":"7,37 * * * *","recurring":true,"prompt":"hi"}` (CronCreate in the session). The cron stayed listed in the later Stop input of the same session. Keys: `id`, `schedule` (cron expression), `recurring` (boolean), `prompt`.

### Stop input top-level keys

`background_tasks`, `cwd`, `effort`, `hook_event_name`, `last_assistant_message`, `permission_mode`, `prompt_id`, `session_crons`, `session_id`, `stop_hook_active`, `transcript_path`. A `-p` run stays alive until a background shell finishes, and the Stop hook fires again after the completion turn.

### Which output channel reaches the model

Each channel was emitted by a Stop hook with a distinctive marker. Verified two ways: the isolated transcript JSONL, and a second turn (`--resume`) asking the model to quote any MARKER- text in the conversation.

- exit code 2 with the text on stderr: reaches the model. The transcript holds a meta user message "Stop hook feedback: [hook path]: MARKER", the model replied about the marker in the same run (the turn continues). This is the only channel that reached the model.
- `systemMessage` in JSON on stdout, exit 0: human only. Stored in the transcript as a `hook_system_message` attachment, but the model answered NONE when asked for the marker.
- stderr with exit 0: human only (stored as hook output in the transcript); the model answered NONE.

Consequence. The #1344 warning is a `systemMessage`, so it reaches the human, not the model. A model-visible warning needs exit code 2, which also makes the turn continue (the agent must act on it, and a hook that always exits 2 would loop; `stop_hook_active` is true on the retry and the hook must then stand down). That is the design question for #1600 item 3.

### Not tested

`decision: block` JSON output, SubagentStop's entry shapes (same keys expected), other task types (workflows, remote tasks), and exit 2 for a SubagentStop hook.
