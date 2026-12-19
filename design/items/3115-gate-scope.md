The local gate skips the Rust steps for a change Rust cannot see (#3115; no schema change; 2026-12-18).

The gate took 1943 s for a five-file Rust change and ran every step for every change, including a changelog fragment (#3104). `proto/scripts/gate-scope` compares the commits since the merge base with origin/main and answers `rust: no` only when every changed file is independent of Rust: outside `proto/`, `.github/`, `release/`, `install/`, `fixtures/`, `wire/`, the Cargo and toolchain files and the top level (a hygiene test lists it), and not named by its exact path in any Rust source under `proto/`. A test that reads a client file or a document names it, so the rule follows the tests as they change.

The gate then skips the eleven steps that only compile or test Rust (clippy, builds, jev-http, workspace tests, immune to an inherited bundle, cargo deny, test-clock, property tests and models, shuttle, crates.io dry run, licence notices), prints each with its reason, keeps the step count at 16, and runs fmt, the release and shell checks, coordbench, the bench scenarios and the TypeScript tests as before.

Anything the script cannot work out (no repository, no origin/main, no difference, an unreadable answer) is a full run. `--full` and `GATE_FULL=1` force one, and the nightly gate always runs everything and is the backstop.

A replay of the rule over the last 40 merged pull requests would have skipped the Rust steps for 15 and run them for 25. None of the 15 later failed on main because of its own change: one Rust test flaked on an unrelated merge, one run lost its network, and four were cancelled by later pushes.

Owner decision 2026-12-18 on #3115: a conservative filter with a guard test and the nightly full run. Not in this item: selecting the script tests of step 11 (about 834 s) by path, running step 11 in parallel, and the same map for CI (#3113).
