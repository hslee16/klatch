Numbered seats for sessions that share a typed name (#3453; no schema change; 2026-12-28).
The failure was two sessions started in one directory under one `KLATCH_NAME` taking one seat from each other (#2771).
A typed name is now a base name for an interactive Claude Code session in a terminal: the session takes the lowest free
of `name`, `name-2`, up to `name-8`, and with it the mail waiting there. It keeps its number for the whole of its life;
a session start that is not a compaction, and finds the number held by a live holder, takes the next free one. No live
holder is ever displaced, `@name` reaches `name` only, and past the eighth the claim is refused as before.

   What counts as interactive is the harness registry's record: kind `interactive` and entrypoint `cli`. `claude -p`,
   the SDKs, the desktop app and a session with no record are not numbered and behave as before, as do `--as-member`,
   `KLATCH_SEAT=ephemeral` and dynamic seats. A command the agent runs follows the number its session's hooks settled,
   found by the session id the harness sets; until a second number has ever been claimed it looks for nothing. The
   channel server settles the same number by the same rule, so it does not push the mail of another seat.

   Left for later: Codex (nothing yet tells an interactive Codex session from `codex exec` without reading Codex's own
   files), the name a person gave with `claude --name`, and the repository directory name as the base when none is typed.
