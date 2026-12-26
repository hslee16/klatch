A room may carry a cap on open PRs (#3062; no schema change; 2026-12-26). `klatch pr-cap ROOM N|off`, set by the room's creator and kept in the policy table. A `pr:` claim for a PR no live claim holds is refused when the room already has N such PRs; a renewal is never refused. Only live claims count, so a lapsed claim frees its place and klatch never reads GitHub.

    Not built: an automatic `overlap:` line to both members, which needs a decision on who posts it.
