`dm` sends only when the room's record names the sender and the recipient (#2349; adds to item 6; no schema or wire change; 2026-12-08).
`valid_name` allows dots and the room is `dm.<lo>.<hi>`, so two pairs can make one name: (`a.b`, `c`) and (`a`, `b.c`), and also two pairs that share a member, (`b.c.b`, `c.b`) and (`b.c`, `b.c.b`). `dm` checked only that the sender was in the recorded pair, so in the second case a message to one member was posted into the room shared with another.

**Choice.** The record `dm:<room>` must name exactly the sender and the recipient, or the call is refused with the rule `dm-members`, recorded like other refusals, and nothing is posted or seated. The look for a record and its write are one store transaction, so a colliding pair starting at the same moment cannot replace the record under a message already sent.

**Not changed here.** The room names stay as they are, so the second of two colliding pairs still cannot direct message each other. Changing the names affects existing rooms and is left to the owner on #2349.
