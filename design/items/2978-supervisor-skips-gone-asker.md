The ask supervisor starts no helper for an ask whose asker is gone (#2978, refines #1170; no schema change; 2026-12-16).
Owner decision 2026-12-16: a paid helper is not started for an asker that has exited or said done. The supervisor reads
`klatch who ROOM --all` once a pass, next to `klatch asks`. Gone means one of two things only: the asker's status starts
with `done` (the status `klatch status` sets and `done session ended` from the SessionEnd hook, the same field
`Board::ended` and the gone-asker note use; a later post or claim clears it), or the list has members and the asker is
not one of them.

    When in doubt the asker is alive: silence alone, however long, is not gone (an asker can sit idle waiting for its
    answer); an asker last seen more than a minute after it said done is alive; a `who` that fails, lists nobody or has a
    shape not understood skips nothing. A posted `status: done` without `klatch status` does not count, because the board
    keeps showing that text after a later ask from the same member. The skipped ask is not closed, claimed or posted
    about: it stays open and visible, takes no helper slot and no budget, is looked at again every pass, and gets its
    helper if the asker is back. A helper already running is left to end.

    Limit: a session killed without its SessionEnd hook is not shown as ended by `who` (the liveness probe of #790 has
    no read command), so its ask still starts a helper until the member is removed after a day.
