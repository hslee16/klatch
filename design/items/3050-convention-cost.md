What klatch's text costs a session is measured and capped (#3050; no schema, wire or wording change; 2026-12-27).
`proto/klatch/tests/convention_cost.rs` holds byte caps on the full brief, the compact brief, the session start and a busy turn, so a change that grows them raises a cap on purpose. Sizes count the binary's path as `klatch`; a real install adds its own path length to every command line.

    Measured that way, in bytes (tokens are roughly bytes divided by four, an estimate, not a tokenizer count): full brief 3342, `klatch convention --compact` 1064, session start 3227 with 2 members, 3269 with 8 and 3274 with 30, a quiet turn 0, a turn with 10 unread messages 950 at every room size. So the fixed text is the cost that matters: the room's size moves the session start by under 50 bytes, and a turn is bounded by what is unread.

    The compact brief stays an explicit choice for members that run no klatch hooks. It is not selected at session start: it says mail does not arrive by itself, which is false for a hooked session, and it drops taught behaviour, so both need the owner's decision. A comparison on a small model needs an approved budget.
