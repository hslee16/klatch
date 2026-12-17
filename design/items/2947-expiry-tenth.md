A credential is warned about in the last tenth of its own life (#2947, refines #2864; no schema change; 2026-12-16).
Owner decision 2026-12-16. The default `--max-life` is 24 hours and the old threshold was 24 hours, so every default credential was warned about from the first second. The life is from issue to the hard end (`domain::time_left::warn_from`, the one place the rule lives): 2h 24m for a default credential, 3 days for a 30 day one. A tenth is rounded up.

    An issue time that is zero or less, not before the end, or later than now says nothing about the life, so the warning then starts 24 hours before the end. An ended credential is always past the start.

    `doctor` names a credential whose idle timeout has passed while its cap is ahead as ended: it is never renewed again, and the old threshold still listed a default one. Past the hard end `doctor` says nothing, as before (the row stays until revoked, so it would warn for ever).

    `gh-watch status` does not open the store, so `credential-end --warn-from` prints the end and the start of the warning, and the receiver records both. It is a new flag, so an older receiver still reads the plain answer and warns 24 hours ahead, and a newer one falls back to the plain form with an older klatch and does the same. `worker list` prints times and has no threshold, so it is unchanged.
