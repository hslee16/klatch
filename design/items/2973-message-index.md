Protocol words are found through an index on the first characters of each message, outside the schema version (#2973; 2026-12-16).
`words`, which reads a room's asks, answers, questions, tasks and pull request words at any depth, tested every message of the room. The index `messages_room_head` on `(room, substr(body,1,3))` now names the rows to test, so ordinary chatter is not read. What matches is still decided by the same exact prefix test and the same opening of sealed bodies.

    The index is not a migration step (owner decision, 2026-12-16): each open creates it if it is missing, after the schema transaction, and ignores a failure, because the queries answer the same without it. An older klatch opens the store as before, SQLite keeps the index up to date on its writes, and its own queries do not change plan. The index holds three characters of each body inside the encrypted file (`kla` for a sealed one).

    The statement orders by `+seq`, or SQLite reads the whole room through `messages_room_seq` to avoid the sort. It does not use `INDEXED BY`, which would fail on a store without the index. A word shorter than three characters reads the whole room.

    A sealed body is ciphertext on disk, so every sealed message of a label the reader holds a key for is still read and opened. Closed asks are still read. Chatter that begins with the same three characters as a word is read and then dropped by the exact test.

    Measured on a throwaway store in a release build, 100000 messages of which 1 in 100 is an ask: building the index took 119 ms once and added 1.4 MB (at 10000 messages, 12 ms); a later open took 0.9 ms. A bare SQL scan for one word took 77 ms without the index; `words` for all ask words, rows decoded, takes 8.7 ms with it.
