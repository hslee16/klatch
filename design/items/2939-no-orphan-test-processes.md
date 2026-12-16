No test process outlives the run that started it (#2939; tests and scripts only; no schema change; 2026-12-16).
Owner requirement of 2026-12-16: nothing in this repository may leave orphaned processes. A cleanup in the parent
(`Drop`, `tearDown`, a shell `trap`) does not run when the parent is killed with kill -9, so anything that would run on
for ever must end by itself. Two forms are used. A loop bounds itself (a count, and `kill -0` of the process that
started it). Anything that cannot (a blocked FIFO open, a server, a watcher) is given the one guard,
`proto/klatch/tests/common/orphan-guard.sh`: a few lines of shell that kill -9 the target (a pid, or a process group as
a negative number) when the watched process is gone or after a bound, and end by themselves when the target does. Rust
tests reach it through `orphan_guard.rs` (`spawn().guarded()`), the Python and TypeScript clients through `daemon_wait`,
the gh-watch tests through `gh_watch_testlib.guard`. The guard has its own process group, so a kill of the test's group
does not take it too. A plain `sleep` of a minute or two is left as it is: it ends by itself. Intended long-running
processes (`gh-watch ensure`, `klatch-server daemon`) are not changed. The experiment harnesses under `experiments/`
were not changed and are ticketed.
