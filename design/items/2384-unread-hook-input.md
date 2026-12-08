An unreadable hook input is said, and never guessed from (#2384)
**Three cases, told apart from no input.** A hook's standard input can be over 1 MiB, not finished within 1.5 s, or not JSON. A terminal, an empty pipe or only whitespace is still "no input" and behaves as before. Neither limit changed.

**Nothing new is blocked.** `PreToolUse` allows the call as before and now says it was not checked (both the blocking and the warning hook). `PostToolUse`, `UserPromptSubmit` and `SessionStart` add one line to the context and to the human; `Stop` and `SubagentStop` tell the human only; `SessionEnd` writes it to standard error. The line holds a fixed reason and nothing from the input.

**Who the hook is.** A typed name or a key bundle works as before. Otherwise only the top-level `session_id` that did arrive counts, under the rule of section 25.16. Without one the hook does not walk up the process tree and does not take `CODEX_THREAD_ID`: it acts as nobody. So a late `SessionEnd` that names no session releases nothing and its claims lapse by their TTL, and a late `SessionStart` does not join; the wake watcher in that state exits with the reason.

**What is kept from a cut input.** The top-level `session_id`, `agent_id` and `cwd`, read by a JSON parser from the part that arrived, so a subagent's oversized call still leaves the parent's mail unread (#493). A field written after the point of the cut is not seen: an oversized input whose `agent_id` came after the large field would be taken for the session's own.
