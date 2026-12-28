A session launched with the channel flag and `DO_NOT_TRACK` set is told at its start (#3402; no schema change; 2026-12-27).
The session hook inherits the harness's environment, so it sees what `klatch doctor` run from another shell cannot.
The line goes to the agent and, as `systemMessage`, to the person, and so does the missing channel server line of
#3214. A session hook cannot know at start whether a server will appear, so that line stays at the first prompt or tool
result. Not built: a channel state on `who` and the board, which would need the daemon to read each member's process.
