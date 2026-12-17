A member leaves an ask's working room when the ask closes (#2973; no schema version change; 2026-12-17).
A hook runs its statements for every room joined, so `ask-N` rooms of closed asks cost more with every ask. Owner
decision of 2026-12-17: a member leaves such a room when its ask closes, and history stays as it was.

    Leaving is a row in `ask_room_exits`, made at open outside the schema version like the word index. The membership
    row stays: cursors, mute, status, `who`, sealed labels and every read, find and history of a named room are
    unchanged, so no access is lost or gained. Only the walk over "my rooms" (hook digest and the other hook passes,
    and the commands that take no room) skips it. Nothing but the hook walk reads the table, and admin removal,
    pruning, crossing and seat forwarding still see every membership.

    An ask closes by `closed #N`, `closed #N ok`, `closed #N unresolved`, another member's `answer to #N:` or the
    human's close-ask, under the rules of the board (a review ask needs another closer). Declined, failed, partial and
    need-info do not close. Every room numbers its own messages, so `ask-N` is left only when no room has an open ask N
    and at least one has a closed one.

    A member stays while it has a live claim there, unshown mail for it or a mention of its own not yet shown to the one
    named, a delivery or crossing line still to hear, or while the room has an open ask or question. Its next hook
    looks again after showing the room. A reopen puts everyone back. A join, a post or a claim puts that member back
    and it stays. A mention, a broadcast, or a new ask or question in the room calls members back until shown.
    Triggers cover a post or claim by an older klatch.

    Given up: a member that left is not shown later messages there that are not directed to it; it can read them.
    A store that gets the table marks its working room members to be looked at once, on their next hook. Stored open
    state for asks, forced checkpoints and hooks that give up are not part of this and wait for a load measurement.
