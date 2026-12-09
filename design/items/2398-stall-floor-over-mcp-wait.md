`klatch-server https --stall-secs` floor now exceeds the longest `klatch_wait` (#2398; no schema or wire change; 2026-12-09).

What the ticket asks. The floor was twice the event stream heartbeat (30 seconds). A `POST /mcp` `klatch_wait` moves no byte on the client socket while it waits, up to 55 seconds (default 30), so any accepted value from 30 to 54 cut a wait in progress and the client saw a dropped connection instead of "nothing arrived".

What was done. `stall_floor` is now the larger of twice the heartbeat and `MAX_WAIT_SECS` plus five (60 seconds). `MAX_WAIT_SECS` in `session/mcp.rs` is public and is the only place the bound lives. A value below the floor is refused naming both causes; the floor itself is accepted. The debug-only test knob still lowers the floor to one. The default stall time (`DEFAULT_STALL`, 60 seconds) already meets the floor; a test now pins that.

Not covered. Only `--stall-secs` and the default are checked; a connection that sits in a wait longer than the stall time through some other path is not exempted. No run against a real network path.
