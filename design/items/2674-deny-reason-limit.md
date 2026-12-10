A deny reason has a limit of its own

A reviewer's deny reason is limited to 1,024 bytes, as the named constant `MAX_DENY_REASON_BYTES`, not `MAX_POST_BYTES` (owner decision, #2674). A reason is short prose held whole in the queue row and the audit. `Verdict::is_oversize_deny` and the fixed refusal text use it; a redaction keeps `MAX_POST_BYTES`.
