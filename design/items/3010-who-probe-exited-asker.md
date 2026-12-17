`who --probe` shows an exited process, and the ask supervisor skips that asker (#3010, refines #2978; no schema or wire change; 2026-12-16).
The liveness probe of #790 already told a killed session from a quiet one (it checks the recorded pid, its start time and
the program, never silence), but no read command printed the verdict. `klatch who ROOM --probe` now appends
`process: exited` right after `(liveness, not progress)`, before any text a member wrote, for each member of the room with
a recorded session that the probe finds `Gone` (`Gateway::exited_members`, the judgement of `process_exited` from one read
of the process table). It is opt-in, so plain `who` prints what it did and reads no process table. No mark means alive or
unknown. Over a gateway the flag is refused as unsupported.

    The supervisor asks with `--probe` and, when that fails (an older klatch, a gateway), without it. It treats a marked
    asker as gone unless the line also shows a park (a parked session is never skipped, so a killed parked asker is
    skipped only once klatch stops showing the park) or a `done` status (the #2978 rules decide there: a name seen well
    after it said done may be in use by another process, so it stays alive).

    Limits: a session of another machine or user, a member with no Claude Code session record and a record that is gone
    or unreadable are never marked. A name whose recorded session ended and which is now used by a process that records no
    session is marked. A blocker in `could-answer` was not chosen: an ask whose asker exited may still be answered, and
    ask routing reads `could-answer`.
