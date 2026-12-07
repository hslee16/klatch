A direct message seats its recipient and is not the recipient's presence (#2326; changes part of item 6; no schema change; 2026-12-07).
`dm` joined both members after the post, and `join` is the presence touch, so each message refreshed the recipient's last-seen and `who` and `receipt` reported a member that had run nothing as just seen. A write by one member is not another member's presence (the rule of #555 for cursors).

**Choice.** The store has `seat(room, member, now)`: a new seat is joined at `now` with a last-seen of 0, which means never seen here; an existing seat is not changed at all; no claim is renewed. The trait default is an error, so a store cannot fall back to `join`. The seat's join time is taken before the post, so it is never newer than the first message and the receipt always lists the recipient.

**Why 0 and not another time.** The join time would say the recipient was seen when it was not. The recipient's last-seen in some other room would be true of that room only, and would tell a sender when a member it may share no room with was last active.

**What shows it.** `who`, the board, a member card and the summary say "never seen" for such a seat; `receipt` says "not seen since the post (never seen in this room)". On the wire `who` gives `last_seen` 0 and `receipt` gives state `never_seen` with `secs` 0. The seat counts as not active, so `who` without `--all` counts it with the members not seen for over 10 minutes, and an ask in the dm room can print the note that nobody there was seen lately.

**Pruning.** Each message used to keep the recipient's seat young. A never-seen seat is now aged from its join time, and a seat in a direct-message room is kept while it holds unread mail no older than the retention, or the recipient would lose the message from its digest. Once that mail is older than the retention the seat goes, as in any room.

**Not changed.** `import_cursor` still stamps a restored seat as seen at the restore time (item for #1579); it has no caller in a shipped command.
