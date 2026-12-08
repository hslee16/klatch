A room is made in one write transaction (#2508, follow-up of #188, #893 and #2339; no schema or wire change; 2026-12-08).
Whether a room was new was read, the act that made it ran, and the creation was noted afterwards. Two members whose first acts on one new name overlapped were both told it was new: the later one replaced the grantor, cleared a room grant made in between and added a second `create-room` row.

  `join`, `post`, `status` and `mute` still ask the guard `CreateRoom` before anything is written. When the answer is that the act would make the room, the room is looked at again inside `Store::atomically` (`BEGIN IMMEDIATE`), and the first row, the grantor, the removal of old grants and the audit row are that one step. The second member waits for the lock, finds the room made, and its act is the use of a room: nothing is noted for it. A record that cannot be written now leaves no room behind, so the next call is a creation again. A room that already exists takes no extra lock.

    The guard is asked outside the transaction, so its refusal is still recorded and a slow guard holds no lock. A member without the capability that is told a name is new is refused, even if another member makes the room a moment later; asking again succeeds as the use of a room.

    Not covered: a direct message of a facilitator checks and records its room on its own path (#2517), and a canary planted on an unused name writes a message with no creation record (#2518). An import restores history and is not a member's act.
