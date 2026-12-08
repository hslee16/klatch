A session is named in one write transaction (#2348, follow-up of #170 and #767; no schema or wire change; 2026-12-08).
Naming a session looked up its member, looked up who held the base name and noted the result as three separate steps. Two sessions starting together under one name (two Codex sessions in one directory) could both find it free and both take it, so they shared one cursor and one author. Two processes of one session could likewise be told two different names.

  A session with no name yet is now looked up, named and noted inside `Store::atomically` (`BEGIN IMMEDIATE`), and looks up its own row again there. The second of two sessions waits for the lock, then sees the first and takes the suffixed name. A session that already has its name reads it without the lock, so ordinary commands wait for no writer. A store that keeps sessions must support `atomically` around them (the conformance test of the sessions feature).

  Considered and left out: a unique index on `sessions.member`. It is a schema change, and the column is not unique by intent: a hook run under a typed name notes its session under that name, so several sessions may rightly point at one member.

  Not done: two sessions that already share a name in a store keep it until their rows are pruned. A typed name (`KLATCH_NAME`, `--as-member`) is still used as given.
