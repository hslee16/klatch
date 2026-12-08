
The client frame `ack` calls `ack` (`Ack`, GUARDED `ack`), admitted like `head`: the stops, the run, the
direct-message pair and the clearance, then the guard, so a refused one writes no member row and answers a refusal
frame with no request id (#2341, `session/tests/wire.rs`). It writes nothing in a room with no message and no
member (#2339, `session/tests/room_create_wire.rs`). In a `refuse` room of `room-require` an `ack` from a member not
on the list is refused (`harness-capability`, #2427, `room_require_seating.rs`). An unknown method answers `unknown_method` and reaches no
gateway call. The wire protocol has no floor act and no `admin` method of its own: `role_act` is the only way in and
it answers `unknown_act` for anything outside the admin agent's list. The floors have a read-only wire form only
(`label_order`, `scrub_check`, decision on #740): the scrub add, remove and list and the label chain and cap writes stay
terminal-only and answer `unknown_method` on the wire (`the_scrub_rules_and_the_label_order_writes_stay_off_the_wire`).

