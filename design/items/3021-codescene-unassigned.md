The hooks module belongs to the session-harness CodeScene component (#3021; no schema change; 2026-12-17).
`hooks/**` is the harness-facing side of a session; `exit_code.rs` is in klatch-core, and the adoption experiment and
`orphan_guard.py` are in experiments-other. Pull request CI does not run the partition check, so the gate finds a missed file.
