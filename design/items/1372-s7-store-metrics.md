S7 declares its store metrics before the preregistration is signed (#1372; no schema change; 2026-12-17).
The owner decided to add `store_metrics` to `scenarios/s7.json` now so it is frozen with the scenario files. Context cost per
member is the figure already defined (`coordination_context_tokens_per_member`, and from the store
`hook_digest_bytes_per_member`). Store growth is two totals for the team: `messages_stored` from the counts-only store export,
and `store_bytes`, the size of `rooms.db` and its write-ahead log, which the harness measures itself because the export carries
no size. Both are descriptive, with no significance claim, and null in a B arm. The metric version is unchanged, since no
existing figure changes meaning.

    The report shows both per arm in the per-metric table of each size; the scaling table and plot are unchanged.
