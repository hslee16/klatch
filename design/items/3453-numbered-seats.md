Numbered seats for sessions that share a typed name (#3453; no schema change; 2026-12-28).
The failure was two sessions started in one directory under one `KLATCH_NAME` taking one seat from each other (#2771).
A typed name is now a base name for an interactive Claude Code session (terminal or desktop app): the session takes the lowest free
of `name`, `name-2`, up to `name-8`, and with it the mail waiting there. It keeps its number for the whole of its life;
a session start that is not a compaction, and finds the number held by a live holder, takes the next free one. No live
holder is ever displaced, `@name` reaches `name` only, and past the eighth the claim is refused as before.

   What counts as interactive is the harness registry's record: kind `interactive` and entrypoint `cli` or `claude-desktop`.
   `claude -p`, the SDKs, the desktop app's own agents (`local-agent`) and a session with no record are not numbered and behave as before, as do `--as-member`,
   `KLATCH_SEAT=ephemeral` and dynamic seats. A command the agent runs follows the number its session's hooks settled,
   found by the session id the harness sets; until a second number has ever been claimed it looks for nothing. The
   channel server settles the same number by the same rule, so it does not push the mail of another seat.

   Second slice (2026-12-28). Two more sources of the base name, for discovered sessions (`--discover`) that count as
   interactive. A name a person typed with `claude --name` (the registry says `nameSource` `user`; generated names say
   `auto` or `derived`), when it is a valid member name, beats `KLATCH_NAME`. It is kept for the session's life
   (policy `launch:<session>`), and a different `KLATCH_NAME` given to one command (a subagent's) still wins. With no
   typed name at all, the base is the name of the repository directory (the nearest `.git` above the session's
   directory; never the home directory), and a plain name another session uses is not taken over. A session that
   already had another name keeps it. `KLATCH_SEAT=ephemeral` opts out of both.

   Observed with Claude Code 2.1.358 (a throwaway session with an empty home): a `KLATCH_NAME` in a settings `env`
   block overrides the one given at launch, so klatch never sees the launch value there. It does not read the harness
   process's environment to recover it; `claude --name` is the way to name one session in such a repository.

   Desktop app (owner, 2026-12-30): included. `claude-desktop` is the value the app's bundle sets for the sessions it
   starts; no desktop session has been observed live. Another program that drives Claude Code through the SDK records
   `sdk-ts` like any SDK script, so it is not numbered; it can set a distinct `KLATCH_NAME` for each session.

   Left for later: Codex (nothing yet tells an interactive Codex session from `codex exec` without reading Codex's own
   files), and a live run.
