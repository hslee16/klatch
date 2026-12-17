The team allowlist has a rule for each command the convention text teaches, in each spelling it can print (#3037; no schema change; 2026-12-17).
The convention writes `<klatch> --discover <verb>` and names the binary as `domain/model_bin.rs` does (the bare `klatch` when PATH finds that file, `~/...` under HOME, else the path), while the launcher's rules named `<absolute path> <verb>` only. `default_allowed` now adds `<spelling> --discover <verb>:*` for the taught verbs; the plain rules are unchanged. `mute` is left out: the text only says what a member who ran it sees.

Not widened: a worker's credential (`KLATCH_IDENTITY_FILE`) decides who it is before discovery is looked at (`member/identity.rs`), and over the daemon socket the caller flags are not read, so `--discover` cannot make a worker another member or give it a store. The bare name gets a rule only when the launcher's PATH finds the same file.

Limits: `status` is not served over the daemon (#2853), so klatch refuses it there; how Claude Code matches these rules was checked only with the matcher in `proto/scripts/test-team.sh`, not with a live worker. The test reads the taught verbs from `convention.rs`.
