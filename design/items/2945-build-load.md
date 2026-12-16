Parallel builders share one heavy-command slot and build with line tables only (#2945; no schema change; 2026-12-16).
Each builder worktree compiles cold on all cores, so several together pushed the load average to about 30 and their target
folders to 94 GB. `proto/scripts/build-slot` runs one heavy command at a time, with `CARGO_BUILD_JOBS` and
`RUST_TEST_THREADS` at 6 unless set.

   It takes two locks. The first is a lock file held with `lockf` or `flock`, which the kernel releases when the holder
   dies, so queued slots need no polling and no stale-lock handling. The second is the gate's heavy-run lock (#2629),
   because a slot that did not take it could run on top of a gate. A command inside a slot or a gate passes through, which
   avoids waiting on its own parent. Where neither tool exists, the heavy-run lock alone serialises.

   `[profile.dev] debug = "line-tables-only"` (the test profile inherits it) keeps file and line in backtraces and drops
   variable and type information. Nothing in the repository's scripts or workflows reads that information:
   `proto/scripts/mutants` already turns debuginfo off, and there is no coverage, sanitiser or debugger script.

   Left for later, in the order of the ticket: fewer integration test binaries, then sccache.
