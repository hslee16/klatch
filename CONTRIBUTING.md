# Contributing

## CI is kept light, on purpose

The human's rule (2026-11-14): **keep CI lightweight for now.** Every pull request runs parallel jobs on Linux, `test` (itself split into lint, three shards and extras), `test-clients` and `repo-checks` (#1349, #3106). The Rust jobs of `test` (lint, shards, extras) run only when `proto/scripts/gate-scope`, the script the local gate asks, finds a change that can touch Rust; `test (ubuntu-latest)` stays the one required check and counts a skipped Rust job as passing only then (`release/check-ci-results.sh`, #3113). A push to main and the nightly gate run everything. A heavier check is added to CI only when it earns its place, and the default for a new
heavy check is a **manual** workflow (`workflow_dispatch`) that is run by hand, not a trigger on pull requests.

**Runs on every pull request** (`.github/workflows/ci.yml`, job `test` for the Rust checks and job `test-clients` for the client suites and recipes, and job `repo-checks` for the release checks, shellcheck, workflow lint and policy checks): `cargo fmt --check`, clippy with warnings as errors, build,
the whole test suite, the `client` and bare feature builds, `cargo publish --dry-run`, the Python and TypeScript
client suites, the launcher demo, the README quickstart, the installer tests, the release version agreement check
(`release/check-versions.sh`), the test-clock tests, shellcheck, actionlint, the licence notices check and, on Linux,
cargo-deny.

The workspace has three crates in `proto/`: `klatch` (the library and the network-free binary), `klatch-bench` and
`klatch-server` (epic #1056: whatever opens a socket lives there, with its own scan test; `klatch-server channel` is a
Claude Code channel, see `proto/klatch-server/README.md`; not published).

**Not in CI (run by hand when you need them):**

| What | How |
|---|---|
| the bench (all scenarios) | `cargo test -p klatch-bench -- --ignored`, or `cargo run -p klatch-bench` |
| timing budgets | `klatch-bench --budgets proto/klatch-bench/baseline.json` |
| bench history and drift (outside the repo; see the design item 209) | `klatch-bench --record` after a run, then `klatch-bench --trend` (flags a metric over 1.5x baseline in each of the last 5 runs) |
| Linux portability (glibc needs, musl static builds) | Actions, Linux portability, Run workflow; switch it on for pull requests at v1.0 |
| Linux key custody (the Secret Service against a real gnome-keyring, the headless fallbacks, key latency) | `proto/linux-keys/run.sh` (Docker; `--bench` adds latency), or Actions, Linux keys, Run workflow; run it after changing `proto/klatch/src/keys`, `member/custody.rs` or `proto/linux-keys` |
| mutation survivors of `keys::linux` (`src/keys/linux.rs` is not compiled on macOS; cargo-mutants on an ubuntu runner, #1602) | Actions, Linux mutants, Run workflow, or `gh workflow run linux-mutants.yml` (input `file`, default `src/keys/linux.rs`); the artifact `linux-mutants-out-0` holds `mutants.out` (`missed.txt` lists the survivors) and a builder then pins each one with a test. For a module of `proto/scripts/mutants`: `-f module=NAME -f shards=N` (one artifact per shard; these are Linux numbers, #2293) A shard that lost its runner is repeated alone with `-f only=N` (same `module` and `shards`); watch the live log, which names each mutant as it starts (#3444). |
| the declared minimum Rust (builds and compiles the tests with exactly the `rust-version` of `proto/Cargo.toml`, #2176) | Actions, Min Rust, Run workflow, or `gh workflow run min-rust.yml`; on failure raise `rust-version` in `Cargo.toml`, the README and `proto/klatch/tests/rust_version.rs` together |
| release dry run (every build a release does, nothing published) | Actions, Release dry run, Run workflow |
| fuzzing | `cargo +nightly fuzz run decode` in `proto/klatch` |

If you are about to add a CI job, ask: does it need to run on every pull request, and does it stay under a couple of
minutes? If not, make it manual and say how to run it here.

## Property tests

klatch uses [Hegel](https://hegel.dev) (the `hegeltest` crate, a dev-dependency, pinned exactly because it is beta
software) for property tests: instead of one example, a test states something that must hold for every input and Hegel
generates cases to try to break it. They live in `proto/klatch/tests/properties.rs` (pure functions) and
`proto/klatch/tests/models.rs` (model-based: a random sequence of claims, releases, posts, parks, reads and acknowledgements
is run against the real gateway and a tiny separate model, which must agree after every step; also the exhaustive role table). Two that need the
store's insides live in the lib (`store/sqlite/tests/review.rs` and `migration_property.rs`); the gate runs them again at its
budget, about half a minute. They run inside the
normal `cargo test`: the properties and the models take a few seconds together (100 cases each; the gate runs them at 500 in its property step, about two minutes with the other properties). **A pass is evidence, not proof**: it means no
counterexample was found in the cases tried. Do not call anything property tested "proven".

**Run**

```
cargo test -p klatch --test properties                                  # the default 100 cases each
HEGEL_TEST_CASES=100000 cargo test -p klatch --test properties          # a long run, by hand (not in CI)
HEGEL_TEST_CASES=3000 cargo test -p klatch --test models                # 3000 sequences each: about half a minute
HEGEL_SEED=7 cargo test -p klatch --test properties                     # a fixed seed, to repeat a run exactly
cargo test -p klatch --test crypto                                      # sealed values and recovery codes: properties and pinned vectors
```

**Write** (copy one from the file)

```rust
#[hegel::test]
fn name_says_what_always_holds(tc: TestCase) {
    let indices = tc.draw(gs::vecs(gs::integers::<u8>().max_value(6)));   // draw plain integers ...
    let value = value_from(&indices);                                      // ... and map them to values here
    assert!(property_of(value));
}
```

Draw plain integers, vectors and booleans and build the values you want from them inside the test: Hegel can print and
shrink those with no further setup (a `.map` closure or a helper returning `impl Generator` is not printable and the
compiler will tell you so). Generate *structured* inputs on purpose (path segments such as `..` and the empty string,
not arbitrary text, which almost never produces them). Use `tc.assume(condition)` to discard cases that do not apply.
Make the property strong enough to notice a bug: a property that a wrong implementation also satisfies proves nothing.
A good check is to plant the bug in the real code temporarily and watch the property fail.

**The planted-bug rule.** A property is kept only if you have shown it can fail: for each new property or model rule,
break the real code on purpose (one changed operator or dropped condition in the code it covers), run the test with a
fixed seed (`HEGEL_SEED=12345 HEGEL_TEST_CASES=500`), see it fail, then revert, and record the plant and the result in
RESEARCH-NOTES (section 42.8 has the table). A plant that is not caught means the property is too weak or the model
cannot reach the state: strengthen it (a model with no park or lease could never see a lease being shortened). Bound
every loop in a property (a bug that stops a pager advancing must fail the test, not hang it). Keep the whole property
run in the gate under about 15 seconds; slower properties belong in `--long` only.

**Replay a failure.** A failing property prints the smallest input it found and a line like
`#[hegel::reproduce_failure("AAUAAAAB...")]`. Add that attribute under `#[hegel::test]` and the failure replays from the
blob alone, with no luck involved, so a failure seen in CI can be replayed on your machine. Hegel also keeps failures in
`.hegel/examples/` (ignored by git) and replays them first on the next run in the same directory; delete the directory
to forget them. Remove the attribute once the bug is fixed.

**Why `static-engine`.** The dev-dependency turns on the `static-engine` feature. Without it the crate runs a nested
`cargo build` of its engine at build time, which resolves dependencies outside our lockfile where `--locked` and
`cargo-deny` cannot see them. Keep the feature on. (RESEARCH-NOTES section 42 has the measurements.)

## Shuttle tests of the thread code (by hand; a 200-schedule smoke runs in the gate)

`proto/klatch/src/shuttle_tests.rs` runs the in-process shared-state code (message id counter, session and client reader
threads, `sync::within`) under [Shuttle](https://github.com/awslabs/shuttle), which runs a test many times with a random
order of the threads' steps. Code that shares state between threads imports its primitives from `crate::sync`
(`std` normally, Shuttle's under `--cfg shuttle`), never from `std::sync` or `std::thread` directly.

```
proto/scripts/shuttle              2000 schedules per test, seed 406
proto/scripts/shuttle long         200000 schedules per test (about a minute)
proto/scripts/shuttle mutations    plant each bug in the real code: every test must fail; the file is restored
SHUTTLE_SEED=7 SHUTTLE_ITERS=50000 proto/scripts/shuttle
```

A pass means no failing schedule among those tried, not that none exists. Shuttle has no clock: only `sync::within`
has a stand-in (a timer thread, so its limit can pass at any step), and every other time limit is untested by it. It
cannot see SQLite, `flock` or the OS (RESEARCH-NOTES sections 53.5 and 53.7). A new test needs a planted bug in `mutations` that it catches.
The Shuttle build uses its own `proto/target/shuttle` and the ordinary tests do not run in it.

## The Quint model of claims and leases (checked by hand; only the replay test runs in the gate)

`proto/klatch/models/claims.qnt` is a [Quint](https://quint-lang.org) model of the claim and lease protocol of one
room: overlap and exclusive or shared scopes, expiry, renewal to a claim's own ttl, liveness leases, parking, the 24
hour cap and the cycle-of-waits (deadlock) rule (DESIGN section 32 item 76). Its invariants have names
(`NoOverlappingLiveExclusive`, `LeaseWithinCap`, `RenewNeverRevives`, `DeadlockFlagExact` and others, listed at the
foot of the file) and are checked by [Apalache](https://apalache-mc.org). **Say "model checked up to N steps and M
members", never "proven"**: Apalache covers every behaviour up to a bound, and the model leaves out asks, anchors, rooms
and membership changes (the header of the file lists what).

```
proto/scripts/quint-check                 # random runs, then Apalache on each invariant (8 steps; about half an hour)
proto/scripts/quint-check findings        # the known findings: each is EXPECTED to be violated, and has a ticket
proto/scripts/quint-check mutations       # plant each bug in the model: each must be caught by its invariant
proto/scripts/quint-check mutate capOff   # one planted bug
proto/scripts/quint-check traces          # rewrite the traces in proto/klatch/models/traces
proto/scripts/quint-check versions
```

Install the tools outside the repository: `npm i --prefix ~/.local/share/klatch-quint @informalsystems/quint` (last
run with Quint 0.33.1; set `QUINT_BIN` to use another path), and Quint downloads Apalache into `~/.quint` the first
time it verifies (last run with Apalache 0.62.4, Node 22, Java 22). When you change claim, renewal, park or lease
behaviour, change the model with it, run `quint-check`, and run `quint-check traces` if the model's actions changed.

The link to the real code is `proto/klatch/tests/model_replay.rs`. It reads the traces (ITF JSON, one witness per
event from Apalache and some long random ones from `quint run`) and executes every step against `Gateway` over
`SqliteStore::open_in_memory`: a claim, release, read (renewal), post, `parked:` post, or a liveness probe made up by
the test. After each step the outcome (taken, refused by whom, told to yield, over the cap) and the live claims with owner,
scope and expiry must equal the model's. The few committed traces replay in an ordinary `cargo test` in well under a
second; `KLATCH_MODEL_TRACES=dir cargo test -p klatch --test rooms model_replay::` replays traces you just made.

## Before you open a pull request: the local gate

```
proto/scripts/gate            # about 25 minutes for a Rust change (see below), less when the change cannot touch Rust; stops at the first failure and says how to replay it
proto/scripts/gate --full     # every step, even when the change cannot touch Rust (the nightly gate always does)
proto/scripts/gate --long     # 5000 property cases and sequences each, by hand, takes minutes
```

Scope (#3115): when every file a change touches is independent of Rust (a changelog fragment, a research note, a Python,
TypeScript or coordbench file that no Rust source names), the gate skips the eleven steps that only compile or test Rust,
names each skipped step with its reason, and runs the rest. `proto/scripts/gate-scope` decides; a file under `proto/`,
`.github/`, `release/`, `install/`, `fixtures/` or `wire/`, a top-level file, or a file a Rust source names by its exact path
is Rust-relevant, and anything it cannot work out is a full run. `--full` or `GATE_FULL=1` forces every step. Step 11 has a narrower rule (`gate-scope --tools`): when no changed file is a script, a release check, a workflow, a manifest or a file a script of `proto/scripts` or `install/` names, the script tests of `proto/scripts` (most of step 11's time) are skipped and the gate says so. When the Rust steps are skipped, `gate-scope --suites` also reads `release/suite-map.list` (#3113) and the gate skips what the changed paths cannot reach: the coordbench, bench scenario and TypeScript steps, and in step 11 the Python client tests (about 100 s) and the experiment tests (about 57 s); a path with no line in the map runs them all, and the gate test `gate-scope --unmapped` fails until a new directory has one. CI does not read the map: it keeps the Rust rule above.

Time: over 20 full runs recorded on one machine in December 2026, the gate took a median of 1455 s (1019 to 1714 s), not counting a wait for the build slot. The largest steps were release and shell checks (median 585 s), coordbench (252 s), workspace tests (181 s), property tests and models (112 s) and bench scenarios (103 s). A loaded machine is slower (#3104).

Commit first: the gate checks the commit CI will see, and it refuses (naming the files, running nothing) when a tracked file has uncommitted changes, because fmt, clippy and the tests read the working tree and a file edited after the commit could pass here and fail in CI (#763). `--allow-dirty` checks the working tree anyway and says so.

When step 11, the release and shell checks (some 70 scripts and linters), fails, the gate prints the failing command line and the last 40 lines of its stdout and stderr; a passing check prints nothing. To keep the full output of every check of that step, run `GATE_LOG=/tmp/gate.log proto/scripts/gate`; each check's command line, output and exit status are appended to that file (off by default) (#1081).

It runs, in order: `cargo fmt --check`, clippy with warnings as errors, the workspace tests, `cargo deny` (skipped, with
a note, if it is not installed), the test-clock tests (the list CI runs too, `release/test-clock.list`; a new test-clock test goes there, #2447), the property tests and models with a bigger budget (500 cases
each, one fixed seed), the repository's own checks (release numbers agree, the installer, the README quickstart,
shellcheck), and the fast subset of the coordbench tests (`experiments/coordbench/run_tests.py`; CI runs none of them, #1471;
about four minutes, no network, no model, no credential; the full suite is `KLATCH_BIN=proto/target/debug/klatch python3 -I
experiments/coordbench/run_tests.py --all`, about ten minutes, run it when you change the harness), then the non-timing bench scenarios (`klatch-bench --layer functional` and `--layer fault`, about two minutes, no network; CI runs none of them, #2438; the scale layer and the timing budgets stay manual, see the table above). The Hegel seed comes from the commit you are on, so a failure repeats exactly and each commit tries
different cases; when a Hegel step fails the gate prints the exact `HEGEL_SEED=... cargo test` command to replay it.

It is stricter than CI on purpose, because CI stays light (see above): CI runs the cheap subset on every pull request
and does not call this script. The cheap repository checks (the release number, the changelog, design and research fragment
checks, the sigpipe and timeout guards, the release script tests; pure shell or python, no build, no network, about two
minutes together) are ONE list, `release/cheap-checks.list`, that both the gate and the `repo-checks` job run through
`release/run-cheap-checks.sh` (#2185), so a pull request that turns the gate red on one of them turns CI red; before that
CI ran only some, and two red gates merged green. A new `release/check-*.sh` or `release/test-*.sh` goes in that list, or
in `release/cheap-checks.gate-only` with the reason CI cannot run it; `release/check-cheap-checks.sh` fails otherwise.
The gate runs the list's three fragment format checks (`release/*-fragments.sh check`) before its first step, so a badly
formed fragment fails in seconds, and leaves them out of step 11 (#3498); CI runs the whole list.
To run the gate automatically before every push, opt in with
`proto/scripts/install-git-hook` (it writes a pre-push hook, never touches a hook it did not write, and
`--uninstall` removes it; `git push --no-verify` skips it). Nothing installs the hook for you.
`proto/scripts/test-scripts.sh` tests the gate and the installer themselves. The gate runs it in step 11 when the change touches
a gate script (`proto/scripts/gate-scope --gate-scripts` says which files count); otherwise the nightly runs it.

### Measuring the gate and CI (#3105)

**What a skip could have let through.** `proto/scripts/ci-replay` applies the current `gate-scope` rules to the last 100
merged pull requests and prints how many would skip each part, the red runs on `main` by job, and every push to `main`
whose pull request would have skipped the job that failed (read only, REST calls). A red nightly run names no suite, so it
is listed with that week's skipping pull requests for a person to read (#3114).

`GATE_TIMES=<file> proto/scripts/gate` appends one tab separated line per step: the step number, its name, `ok`, `skipped` or `FAILED`, the seconds, the short commit and the one minute load average. A skipped step is a line too, so a record always has the same 16 names, and a failed run ends with its `FAILED` line. Nothing is written unless the variable is set. Keep the files of a few runs and compare the same step across them; read the load column before blaming a step, because a loaded machine doubles the time of a test (#3104). `GATE_CHECK_TIMES=<file>` appends one tab separated line per release and shell check (step 11 and the checks of the later steps that run through the watchdog): the seconds, the exit status, the load and the command, so the largest block of the gate can be read check by check (#3105, #3125). The eight largest independent script tests of that step run two at a time, in four pairs, each through the same watchdog; everything else stays serial, so at most two checks run at once (#3125).

CI numbers come from the REST API only (never GraphQL). Wall time of the `CI` workflow on pull requests (median and 90th percentile, in seconds, over the last 100 completed runs):

```sh
gh api 'repos/hslee16/klatch/actions/runs?per_page=100&event=pull_request&status=completed' --jq '[.workflow_runs[]|select(.name=="CI")|((.updated_at|fromdate)-(.run_started_at|fromdate))]|sort|{n:length,median:.[length/2|floor],p90:.[length*0.9|floor]}'
```

Seconds per job of one run (take the run id from the pull request's checks page or from the call above):

```sh
gh api "repos/hslee16/klatch/actions/runs/RUN_ID/jobs?per_page=100" --jq '.jobs[]|[.name,((.completed_at|fromdate)-(.started_at|fromdate))]|@tsv'
```

The 20 slowest tests of each CI shard of one run (nextest prints a time on every test line; an older `gh` has no `--allow-escape-sequences`, drop the flag there):

```sh
for job in $(gh api "repos/hslee16/klatch/actions/runs/RUN_ID/jobs?per_page=100" --jq '.jobs[]|select(.name|startswith("shard"))|.id'); do
  echo "job $job"; gh api --allow-escape-sequences "repos/hslee16/klatch/actions/jobs/$job/logs" |
    sed -E $'s/\x1b\\[[0-9;]*m//g' | sed -En 's/.* (PASS|SLOW|FAIL) \[ *([0-9.]+)s\] *\([ 0-9\/]+\) (.*)/\2 \3/p' | sort -rn | head -20
done
```

Seconds per job over the last 30 pull request runs of `CI` (median and 90th percentile), the wait before the run's first job started, and which job finished last how often:

```sh
for r in $(gh api 'repos/hslee16/klatch/actions/runs?per_page=100&event=pull_request&status=completed' --jq '[.workflow_runs[]|select(.name=="CI")][:30][]|"\(.id),\(.run_started_at)"'); do
  gh api "repos/hslee16/klatch/actions/runs/${r%,*}/jobs?per_page=100" | jq -c --arg t "${r#*,}" '[.jobs[]|select(.conclusion=="success" or .conclusion=="failure")]|{queue:(([.[].started_at]|min|fromdate)-($t|fromdate)),last:(max_by(.completed_at).name),jobs:[.[]|{name,s:((.completed_at|fromdate)-(.started_at|fromdate))}]}'
done | jq -s 'def q(p): sort|.[length*p|floor]; {queue:{median:([.[].queue]|q(0.5)),p90:([.[].queue]|q(0.9))},last:(group_by(.last)|map({(.[0].last):length})|add),jobs:([.[].jobs[]]|group_by(.name)|map({(.[0].name):{median:([.[].s]|q(0.5)),p90:([.[].s]|q(0.9))}})|add)}'
```

Red pull request runs of `CI` among the last 100, and the runs that passed only on a rerun (the same commit, so not the change's fault):

```sh
gh api 'repos/hslee16/klatch/actions/runs?per_page=100&event=pull_request&status=completed' --jq '[.workflow_runs[]|select(.name=="CI" and (.conclusion=="success" or .conclusion=="failure"))]|{runs:length,red:([.[]|select(.conclusion=="failure")]|length),passed_on_rerun:([.[]|select(.conclusion=="success" and .run_attempt>1)]|length)}'
```

Wall time of the `CodeQL` workflow (median and 90th percentile, seconds):

```sh
gh api 'repos/hslee16/klatch/actions/runs?per_page=100&status=completed' --jq '[.workflow_runs[]|select(.name=="CodeQL")|((.updated_at|fromdate)-(.run_started_at|fromdate))]|sort|{n:length,median:.[length/2|floor],p90:.[length*0.9|floor]}'
```

Minutes from first commit to PR open, and from PR open to merge, over the last 50 merged PRs:

```sh
gh api 'repos/hslee16/klatch/pulls?state=closed&per_page=100' --jq '[.[]|select(.merged_at)][:50][]|"\(.number) \(.created_at) \(.merged_at)"' |
while read -r n opened merged; do
  first=$(gh api "repos/hslee16/klatch/pulls/$n/commits?per_page=100" --jq '[.[].commit.author.date]|min')
  jq -n --arg f "$first" --arg o "$opened" --arg m "$merged" '{to_open:((($o|fromdate)-($f|fromdate))/60),to_merge:((($m|fromdate)-($o|fromdate))/60)}'
done | jq -s 'def q(k;p): [.[][k]]|sort|.[length*p|floor]|.*10|round/10; {n:length,to_open:{median:q("to_open";0.5),p90:q("to_open";0.9)},to_merge:{median:q("to_merge";0.5),p90:q("to_merge";0.9)}}'
```

Local gate time per step is the `GATE_TIMES` record above. Counts of tests (Rust test functions, Python tests, TypeScript tests, shell test scripts):

```sh
git grep -hE '#\[((tokio|hegel)::)?test[](]' -- 'proto/*.rs' | wc -l
git grep -hE '^[[:space:]]*(async )?def test_' -- '*.py' | wc -l
git grep -hE '^[[:space:]]*(it|test)\(' -- '*.ts' '*.mjs' '*.js' | wc -l
git ls-files '*test-*.sh' | wc -l
```

### Keeping the machine usable (#2629)

Gates and whole-lib runs started side by side each start thousands of threads and many temp dirs; on a 12 core machine they have
pushed the load average past 100. The gate and `proto/scripts/test-scripts.sh` therefore run at `nice +10`, cap `CARGO_BUILD_JOBS`
(a third of the cores, 2 to 6, unless you set it) and the test threads of `cargo test` and nextest (half the cores, at least 2; both
caps are lifted when the 1-minute load average is already below a quarter of the cores, `LOWLOAD_QUIET_DIVISOR` in `lowload.sh`, so a
lone run is not slowed, and nice +10 stays),
take a machine-wide lock so one gate or whole-lib run goes at a time (a directory under `/tmp`, shared by every worktree; it
waits up to `KLATCH_HEAVY_WAIT_SECS`, default 3600 (60 minutes), prints who holds it and since when, never kills the holder, takes over a
lock whose holder is gone, and fails with a clear message when the wait runs out), and wait up to `KLATCH_LOAD_WAIT_SECS`
(default 600) while the 1-minute load average is above `KLATCH_LOAD_MAX` (default twice the cores) or swap use is at or above `KLATCH_SWAP_MAX` percent (default 80; 0 turns it off) while free memory is below `KLATCH_MEM_FREE_MIN` percent (default 25), since swap alone stays full long after the pressure is gone, then go on and say so, with the job and thread caps at 2 while swap is high (#3232). If the machine is paging with nothing of yours running, a bloated `fseventsd` is the usual cause: restart it. Run a
whole-lib test the same way: `proto/scripts/heavy cargo test -p klatch --lib`. `KLATCH_FULL_SPEED=1` turns all of it off and
restores the plain commands. CI is not affected: it runs cargo directly and never sources `proto/scripts/lowload.sh`. To compare,
run `KLATCH_FULL_SPEED=1 proto/scripts/gate` and `proto/scripts/gate` on a quiet machine and watch `uptime`.

### One heavy command at a time (#2945)

Builders in parallel worktrees each compile cold, so run every heavy command (cargo clippy, test or build, the gate, the
cheap checks) through `proto/scripts/build-slot`:

```
proto/scripts/build-slot cargo clippy --all-targets -- -D warnings   # from proto/
```

One runs at a time on the machine. It queues on `~/.cache/klatch-build.lock` with `/usr/bin/lockf` (macOS) or `flock`, which
the kernel releases when the holder dies, then takes the heavy-run lock of the gate (above), so the two never overlap;
where neither tool exists only the heavy-run lock serialises. It defaults `CARGO_BUILD_JOBS` and `RUST_TEST_THREADS` to 6
(your values win), runs at `nice +5`, exits with the command's status, and passes a command through when it is already
inside a slot or a gate. `KLATCH_FULL_SPEED=1` turns it off. Its tests are `proto/scripts/test-build-slot.sh`, run by the gate.

Each of those worktrees keeps its build output. `proto/scripts/prune-worktrees` lists the ones under `.claude/worktrees`
that can go and says why it keeps the others; `--apply` removes them (#2968). It removes only a worktree that is merged into
`origin/main`, clean, unlocked, not the one it runs from, holding no ignored file beyond build output, and with no process
working in it or naming it (when `lsof` or `ps` cannot be read, it is kept). Branches are kept and `--force` is never used.
Its tests are `proto/scripts/test-prune-worktrees.sh`, run by the gate.

The dev and test profiles keep line tables only (`debug = "line-tables-only"` in `proto/Cargo.toml`): backtraces still name
file and line. For a debugger session that needs variables, set `CARGO_PROFILE_DEV_DEBUG=2`.

### Bounded proofs of the security functions (Kani, by hand)

```
cargo install --locked kani-verifier && cargo kani setup     # once; downloads CBMC, a few hundred MB
proto/scripts/kani                                           # every harness, one at a time, 15 minutes each at most
proto/scripts/kani clean_path_is_normal                      # one harness
```

`proto/klatch/src/kani_proofs/` (one file per area) holds `#[kani::proof]` harnesses for the pure functions that carry the security
decisions: `clean_path` (through `clean_bytes`), `overlaps`, `valid_name`, `valid_kind`, `valid_scope`,
`scopes_collide`, `LabelChain::dominates`, `min`, `default_cap` and the rules of `LabelChain::new`, `is_loopback`, `check_bind`, the sealed header parse and the framing of the recovery code (not its text handling or its hash).
It is compiled only by `cargo kani` (`cfg(kani)`), so no build, test, CI run or gate step sees it, and they are not run
on pull requests. Run them when you change one of these functions, or before a release.

A pass is a **bounded proof**: no counterexample up to the bounds written above each harness (text of at most N
characters, a chain of at most N names, and so on). It is not a proof for all inputs, and the word "proven" does not
belong next to it. Each harness lists what it leaves out; RESEARCH-NOTES section 52 records the bounds, the results and
the run times, and the tickets filed where a bound left a proof shallow. A harness that runs out of time is reported as
a failure, because a result you cannot read is not a pass. Bolero's Kani engine is not used (it would add a dependency
to reach the same harnesses, and it was not tried end to end; section 52 has the reasoning). Keep harness inputs on
the stack: the solver cannot finish on a function that grows a `String` or `Vec` under a symbolic length, which is why
some functions here take slices (section 52.4).

When you change a function that has a harness, run the harness. When you add a pure security function, add a harness
with its bound and its "not covered" line, and check that it can fail: plant a bug in the real function, see the
harness fail, revert.

### Running a team of headless workers

`proto/scripts/team` runs each task of a tasks file as its own headless Claude Code session (`claude -p`), a distinct verified klatch member with its own credential, git worktree and branch (`alee/<name>`) and hooks. Run it yourself, in your own terminal: issuing credentials refuses inside a coding-agent session by design.

```
cat > tasks.txt <<'EOF'
# name | ticket | prompt
alpha | 101 | Build the thing described in the ticket; open a PR.
  output: a pull request
  where: the ticket and the lobby
  not yours: the docs belong to beta
  done when: the gate passes
EOF
! proto/scripts/team start tasks.txt     # from a Claude Code prompt; or without the ! in a plain terminal
proto/scripts/team status                # running, done, stopped or failed; exit code; cost
proto/scripts/team logs alpha            # tail of the stream-json log
proto/scripts/team stop                  # kill all workers and revoke their credentials
proto/scripts/team smoke                 # one tiny Haiku worker in a throwaway home first
```

**Workers are keyless (#2853).** A worker's bundle holds no store key: its klatch commands go over a Unix socket (`KLATCH_SOCKET`) to `klatch-server daemon`, which holds the key and checks the credential on each request. `klatch-server` must sit beside the klatch binary (or set `TEAM_KLATCH_SERVER`). `start` and `resume` start the daemon when none answers on the socket; a small keeper process stops it once no worker is left, and `team stop`, a failed start and a signal to the keeper stop it too. A daemon you already run is used and left running. `smoke` uses its own daemon in a throwaway home. `TEAM_WAKE=1` is refused (`klatch wake` is not served over the daemon yet), and a worker is refused what the daemon does not serve, such as `claim --anchor`. A keyless worker is bound by its credential, but the socket also accepts a typed name from any process of yours (#161, SECURITY.md).

**The worker allowlist is not a sandbox (#2406).** Workers run in `dontAsk` mode with a list of tool rules, which stops the direct form of a command that no rule names. It does not contain a worker. A worker can write files and run `cargo` (a `build.rs`, a test) or a script, and that is arbitrary code under your account: your files, your `gh` login (so it can merge a pull request whose check is green, or do anything else that login can, including changing branch protection if it administers the repository), the other workers' key bundles and your network. "Never merge" in the brief is an instruction, not a control. Run a team only on tasks and room members you would trust with that, or use the isolation below.

**Isolating workers (#2406).** The default is `TEAM_ISOLATION=sandbox` on macOS: each worker's `claude` runs under `sandbox-exec` with a profile written to `run/NAME.sb`, and with its own limited GitHub token. The profile makes the launcher's `~/.config/gh`, `~/.ssh`, `~/.aws`, `~/.gnupg`, the keychain files, the other workers' bundles and the klatch store and key directories (`KLATCH_HOME` and `~/.klatch`, `KLATCH_KEY_DIR` and `~/.local/state/klatch/keys`) unreadable, denies running `/usr/bin/security`, and allows writes only to the worker's worktree, the repository's `.git`, cargo, claude and cache state, a temp dir and what `TEAM_SANDBOX_WRITABLE` adds. The launcher refuses to start (exit 2, before issuing a credential) without a sandbox tool and a token. A person does these steps once; an agent never does:

1. Make a fine-grained GitHub token for workers on this repository with Contents write (a branch push), Pull requests write and Metadata read, and no Administration. For "cannot merge", also require a review by another account on `main` (branch protection), because a push and a merge both need contents write; or give the token no write at all and have workers open pull requests from a fork.
2. Save it: `umask 077; pbpaste > ~/.klatch-worker-gh-token` (any file with mode 600). The launcher refuses a looser mode, a token that administers the repository and a token it cannot check.
3. Give the worker model access that does not need the keychain, because the profile denies the `security` tool: export `ANTHROPIC_API_KEY` or `CLAUDE_CODE_OAUTH_TOKEN` (from `claude setup-token`) in the launcher's shell.
4. Start: `TEAM_WORKER_GH_TOKEN_FILE=~/.klatch-worker-gh-token proto/scripts/team start tasks.txt`, then `proto/scripts/team smoke` style checks as before.

Not covered by the sandbox: the network is open; a store key held by the keychain service might be reached through its API rather than the `security` tool (not tested), though the store file itself is unreadable; copies of the store kept elsewhere (backups) are not denied; other workers' worktrees stay readable; there is no Linux sandbox yet; `sandbox-exec` is deprecated by Apple; the token still lets code push any branch and open pull requests. `TEAM_ISOLATION=none` removes all of this and says so on every start.

**Run workers isolated (#2406; owner decision 2026-12-13).** Klatch guides and notifies; the OS or the harness enforces isolation. No tool list is a boundary, because `cargo` (a `build.rs`) and `Write` run arbitrary code. Pick one of these for any worker you do not fully trust, and klatch enforces none of them for you except the macOS `sandbox-exec` default described above:

- **A container** (Docker or similar): mount only the worker's worktree, give it a copy of its own key bundle and nothing else from `~/.klatch` or the key directory, and set no `gh` login in it.
- **A separate OS user**: run the worker as an account that cannot read your home, your `gh` login, your ssh keys or the klatch store and key directory.
- **Claude Code sandbox settings**: turn on the harness's own sandbox for the worker's `claude` run (see the Claude Code settings documentation), limiting file writes to the worktree and the network to what the worker needs.

What klatch owns is smaller: the scope of the token a worker holds (a fine-grained token with no Administration, so a worker cannot merge when `main` also requires a review; the launcher refuses a token that administers the repository), the member identity of each worker (a key bundle proves a member, see SECURITY.md), and keeping the store and its key out of a worker's reach: the launcher's bundles hold no key and the macOS profile denies both directories; a container or separate user you set up has to do the same, and needs only the daemon's socket (the daemon accepts its own user only).

Settings are environment variables listed at the top of the script (budget `TEAM_MAX_BUDGET`, wall clock `TEAM_MAX_SECONDS`, `TEAM_MODEL`, `TEAM_ROOM`, `TEAM_LAUNCHER`). `proto/scripts/test-team.sh` tests it with a fake klatch and a fake claude.

## Removing tests (#3111)

Removing a test is cheap to do and expensive to get wrong: several repository guards are tests or checks that read other
tests, and a deleted test can be the only thing that catches a change. Follow this for every removal.

1. One pull request per area (Rust tests, Python and shell tests, documentation tests), with no other change in it.
2. Before removing, grep the repository for each test name, and check the guards that could count it:
   - `release/check-test-modules.sh` (every file beside a `tests/GROUP/main.rs` needs its `mod` line)
   - `proto/klatch/tests/identity_env_isolation.rs`, `proto/klatch/tests/telemetry_guard/`,
     `proto/klatch-server/tests/no_network.rs` and `route_audit.rs` (they scan sources)
   - `proto/klatch/src/gateway/gateway/tests/zero_trust.rs`, `proto/klatch/tests/shared_forward.rs`, `authz_audit.rs`,
     `hygiene.rs` and `keys_zeroized_buffers.rs`
   - `release/check-test-clock.sh` with `release/test-clock.list` (a listed test must exist)
   - the audit rows in `proto/audit/` and other tables that name test functions

   Then run the whole `klatch` library and crate (`proto/scripts/heavy cargo test -p klatch`), not one test target,
   because the guards scan other tests.
3. In the pull request, give each removed test its class and the reason: group 1, clearly tautological; group 2, the
   owner decided it in a linked comment; group 3, never removed. A test tied to an incident (an issue number in its name,
   comment or temporary directory name) is group 3 unless the incident is gone.
4. For a test of code in the module groups of `proto/scripts/mutants`, a mutation comparison is **required** before the
   removal (owner decision, #3111): run the module's mutants with the test and without it, compare the missed lists, and
   give the result in the pull request (cargo-mutants records only the first failing test, so one run cannot show that a
   test catches nothing, and changing one value by hand does not replace the comparison). For other tests, the reading
   and the name search of step 2 are the evidence.
5. After: the gate is green, and the pull request states the tests removed, the tests remaining and the wall time of the
   affected test binaries before and after.

A mutant can make a test allocate without end. `proto/scripts/mutants` therefore runs every test binary under
`proto/scripts/mem-guard`, which kills a process of its run that holds more than `MUTANTS_MAX_MEM_MB` (default 4096;
#3457). A `cargo mutants` run by hand, outside the script, needs the guard too:
`CARGO_TARGET_<HOST>_RUNNER="$PWD/proto/scripts/mem-guard" cargo mutants ...` (the host triple in capitals).

To mutate only what changed since a commit (#3464): `proto/scripts/mutants --since origin/main MODULE`, or on Actions
`-f since=SHA` (or `origin/BRANCH`). It does not replace a full run: a change can leave other code less tested, and a
change to tests alone mutates nothing. An Actions module run is split into 4 jobs at once by default.

A mutation run, local or on Actions with `module`, goes in two stages (`proto/scripts/mutants-two-stage`, #3464): every
mutant runs against the tests named after the module's files (`proto/scripts/mutants --filters MODULE`), and only the
missed and timed out ones run again against every test the run builds. `missed.txt` and the counts are those of one full
run; `log/` holds the second stage only.

## CodeScene components (code health, #1441)

The CodeScene Refactoring Targets tab needs architectural components before it can show local refactoring opportunities. They are defined once, in `.codescene/components.json`, an exact partition of the tracked source files (every `*.rs`, `*.py`, `*.ts`, `*.sh` and shebang script is in exactly one component; no file is in two, because CodeScene's behaviour for overlaps is not documented). `proto/scripts/codescene-components check` verifies that against `git ls-files` and runs in the local gate, so a new directory or source file must be assigned to a component in the same pull request. Nothing here calls CodeScene.

There is no API route: the Cloud components PUT returned 404 even for an empty list (#1542), so the former `apply` subcommand was removed. A human enters the components in the CodeScene UI (Architectural Component Editor), typing or pasting the patterns that `proto/scripts/codescene-components json --root-prefix klatch` prints (or `csv`, see below). `.codescene/components.json` stays the source and `check` verifies the partition offline; `check --file-list FILE --root-prefix klatch` also verifies it against a saved analysis file list.
CodeScene Cloud has no CSV import or export, only the Architectural Component Editor (enter the patterns by hand); `csv` is for the on-prem Enterprise import only. CodeScene names files with the repository root as the first path segment (`klatch/proto/...`), so add `--root-prefix klatch` to `csv` and `json`; the default prefix is empty.

When the analysis has run, compare the Refactoring Targets view with the inventory in #1441.

## Monthly usage review

Once a month the person who owns the store runs `klatch admin stats --since YYYY-MM-DD` (the first day of the period) in their own terminal and types the admin passphrase; `--room ROOM` narrows the room-scoped counts and `--json` prints one object of counts and timestamps for the benchmark ledger under `experiments/` (record it with the ledger entry of that run, never paste the text form into an issue, since it names rooms and members). It prints counts only: messages per room and day, senders and attribution, kinds, asks and the time to a first answer, claims by class, refusals by rule, direct message and private room counts, members, hook runs, admin acts and credential counts; a sealed room shows counts and nothing else. It reads the store read-only and writes one audit row. Read it for what the team does not use (no asks, no direct messages, no answers, a long tail of unverified senders) and file a ticket for each gap; the design item 400 says why it is an admin act.

## Working on klatch

- A coordinating session starts with `proto/scripts/gh-watch ensure` and a Monitor on its log; see `proto/scripts/PR-SWEEP.md`,
  section "At the start of a session". `CLAUDE.md` at the repository root lists the rules an agent follows.
- Never wait with an `until grep` or `sleep` loop (#1340). For a long command start it once with `run_in_background`, post
  `parked:` in the room and end the turn; for a room use `klatch wait ROOM --only PREFIX --timeout S`. One wait per long
  command. Detail and the Claude Code behaviour behind it: [INTEGRATION.md](INTEGRATION.md), "How an agent learns of events
  without a shell loop".
- Run `proto/scripts/gate` before you open a pull request. Branch and open a pull request; never push to `main`. Merge only
  after every check is confirmed green, with `proto/scripts/merge-if-green PR`: it merges only when `test`, `repo-checks`
  and `test-clients` passed on the head it merges (branch protection requires only `test`, #3374). Wait first with
  `gh pr checks PR --watch`.
- Write the test first and watch it fail; say so in the pull request if a test was not red first.
- Check the history before you file, start, close or re-scope a ticket (#2320): `proto/scripts/project-history search "<two or
  three terms>"`, `brief N`, `inflight N`. A new ticket ends with `History checked:` and what you searched. How to read the
  results and their limits: [.claude/skills/project-history/SKILL.md](.claude/skills/project-history/SKILL.md). First use on a
  machine: `proto/scripts/project-history setup`, then a person runs `proto/scripts/project-history token` in their own
  terminal (a read-only token); `refresh` indexes what is new.
- `cd proto && cargo fmt && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` before you
  push (CI fails on a formatting difference). CI and the gate run the tests with `cargo nextest run --workspace --locked`
  (install it with `cargo install cargo-nextest --locked` or `brew install cargo-nextest`; about twice as fast, #1331), then
  `cargo test --workspace --doc --locked` for doctests, which nextest does not run. Without nextest the gate falls back to
  `cargo test --workspace` and says so.
- Property tests (Hegel) are in `proto/klatch/tests/properties.rs`; see "Property tests" above.
- A bug, gap or limitation you find gets a GitHub issue, even if you fix it in the same pull request.
- Parallel pull requests must not share a line (#502). **CHANGELOG:** add a fragment file in `changelog.d/` (see its
  README) and leave the Unreleased section of CHANGELOG.md alone. **DESIGN items:** add a fragment file
  `design/items/<ticket>-<slug>.md` (see its README; line 1 is the item title, the rest is the text) and do not edit
  DESIGN.md or pick an item number; the release assembles the fragments into DESIGN.md with the next numbers in ticket
  order (`release/design-fragments.sh`, #807). Refer to an unassembled item as "the design item for #NNN". Never
  renumber an item already in DESIGN.md. **Research notes:** add a fragment file `research/notes/<ticket>-<slug>.md` (see
  its README; line 1 is the section title, `###` headings are the subsections) and do not append a section to
  RESEARCH-NOTES.md (`release/research-fragments.sh`, #859). Refer to an unassembled note as "the research note for #NNN".
  Never renumber a section already in RESEARCH-NOTES.md.
- Union merge (#1065): the root `.gitattributes` marks a few append-only files `merge=union` (the `mod x;`
  registries `domain/mod.rs`, `gateway/mod.rs`, `gateway/gateway/tests/mod.rs` and the bench `scenarios/mod.rs`), so two branches that each
  add a line at the same place merge with both lines kept and no conflict. The union driver is built in to git: there is
  nothing to configure or register. It applies to merges git runs itself (your `git merge`, `proto/scripts/pr-sweep`, the
  integrator) and NOT on GitHub, which ignores `.gitattributes` merge strategies: GitHub's `mergeable_state` can say
  `dirty` while the local merge is clean, so the integrator merges locally and pushes. A union merge keeps both sides of
  two edits of the SAME line, so after such a merge read the file: a duplicate `mod` or
  `pub use` does not compile, and `release/check-union-duplicates.sh` reports a repeated line. Add a file to
  `.gitattributes` only if its conflicts are always both-sides-added lines and a check catches a duplicate; never a
  file with code bodies. `proto/scripts/test-merge-union.sh` proves it. A union-merged `mod` registry can also be
  in an order rustfmt rejects: after merging main run `proto/scripts/fmt-after-merge` (cargo fmt, commit if changed,
  cargo check; the integrator and pr-sweep run it for you, #1093).
- Adding a gateway method to `Transport` (#1071): the trait is split by area under `proto/klatch/src/gateway/transport/`
  (`messages`, `delivery`, `members`, `hooks`, `claims`, `board`, `review`, `admin`, `access`, `limits`, `scrub`). Each file holds the area's
  trait, its `Direct` impl and its `SharedTransport` forwards (the `forward!` list), so a new method edits ONE area file;
  `transport.rs` and `shared.rs` do not change. A new area is a new file plus one line in `transport.rs` (the `mod`, the
  `areas` re-export and the `Transport` bounds). A wire addition still also touches the client wrappers (`client.rs`,
  `klatch.ts`, the Python client) and PROTOCOL.md (#1069), but not the trait's old shared hotspots.
  `klatch/tests/shared_forward.rs` walks the directory and fails on a method that has no forward.
- Never claim a shared document (DESIGN.md, CHANGELOG.md, RESEARCH-NOTES.md and the like) in a room (#533). A claim is
  exclusive per path and an advisory claim held while its owner waits stalls everyone who needs one line. Put the change
  in a fragment file instead; the claim code has no append-only or section kind, by decision.
- Releases: see [RELEASING.md](RELEASING.md); versions: [VERSIONING.md](VERSIONING.md).

### The steps of a ticket (#3112)

One list of what is done around the code, marked **must** or **may**. A "must" with a condition applies only then. The
rule files named above and `proto/scripts/AGENT-PR-RULES.md` hold the detail; where they differ from this list, they win.
"Feed" means a verified feed room (`gh-watch` up and shown as credentialed).

| # | Step | Mark |
|---|------|------|
| 1 | History check before starting (`proto/scripts/ticket-start N`) | must |
| 2 | Claim `ticket:N` and each file you rewrite, before the first edit | must, in a klatch room |
| 3 | Post `working:`, `checkpoint:`, `parked:`, `status: done` | must, in a klatch room |
| 4 | Commit before the gate (it refuses a dirty tree) | must |
| 5 | `proto/scripts/gate` before the pull request | must |
| 6 | Take the shared build lock (`proto/scripts/build-slot`) and wait for it | must |
| 7 | Changelog fragment in `changelog.d/` | must for a user visible change, else may |
| 8 | Design item in `design/items/` | must when the change records a decision |
| 9 | Research note in `research/notes/` | must when there is research to record |
| 10 | File a ticket for every bug, gap or limitation found, with `History checked:` | must |
| 11 | Open the pull request naming the ticket (`Closes #N`, or `Part of #N` if it stays open) | must |
| 11a | Post `pr: #PR` | must without a feed, else do not |
| 11b | Claim `pr:PR --shared` and keep it renewed | must, in a klatch room |
| 12 | Wait on one event with a timeout, never in a polling loop | must |
| 13 | Wait for CI | must |
| 14 | Post `ready: #PR` and release your claims | must, in a klatch room |
| 15 | Merge (coordinator, or a builder told to) only when the checks are green; merge `main` in, never rebase | must |
| 15a | `proto/scripts/fmt-after-merge` | must after a union merge |
| 16 | Release `pr:PR --note merged` | must, in a klatch room |
| 16a | Post `merged: #PR` | must without a feed, else do not |
| 17 | Run the whole workspace tests and clippy before you push | must |
| 18 | Run the bench after an epic, and extend it if the epic needs it | may |
| 19 | Watch CI with a Monitor (the Claude Code form of step 12) | may |
| 20 | A coordinator reads the lobby history now and then for klatch bugs | may |
| 21 | A coordinator checks the machine's load before starting more builders | may |
