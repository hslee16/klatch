The words of an ended ask are kept apart, so the open asks of a room are read without its closed ones (#2973; store schema version 60; 2026-12-27).
The owner's decision of 2026-12-17 allowed stored open state once a sustained load measurement showed the need; #3047 did (a hook cost 11.5 ms with no closed asks and 143 ms with 10000, linear). `settled_words` names the messages of each ended ask, and the fold behind `open_asks` reads the ask words without them. What ended is still the one domain rule (`ended_at`), so the state only leaves words out.

    It fails toward reading too much: a missing row costs time, never an ask. It is written in the transaction that adds a word naming an ask (posting or import), from unsealed words only, because a reader without the label's key must not have an ask ended for it by a word it cannot see. An ask whose asker has a sealed message after its end is not settled, as that message may be a `reopen`. Sealing a label over existing messages works the state out again, and so does the migration.

    The schema version is bumped because an older binary would add a `reopen` without taking the rows back, and the ask would stay hidden.
