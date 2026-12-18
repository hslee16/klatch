# Mutation testing of the security modules (#407)

Run by hand on 2026-11-17 (`date` at the start: Tue Nov 17 12:15 EST), as DESIGN item 66 and decision #402 prescribe:
before a release, not in CI, not nightly. A surviving mutant in a security relevant function became a GitHub ticket
(#716 to #727). **This measures how good the tests are. It is not a claim that the code is correct, and a module with
few survivors is not thereby secure.**

## Setup

- Tool: cargo-mutants 27.1.0, run through `proto/scripts/mutants` with `proto/klatch/.cargo/mutants.toml`.
- Code: commit d4d0bba (main at the time, "Merge pull request #696"), unchanged. No production code was touched.
- Host: macOS (aarch64), so code under `cfg(target_os = "linux")` was not built and says nothing (see below).
- Bounds: test timeout 3 times the unmutated run (floor 60 s; 220 to 250 s in practice), build timeout 3 times.
  `ulimit -f` 1 GiB per process (added after the disk incident below). Two modules ran at once in separate copies of
  the repository. The whole package test suite (60 test binaries, about 950 unit tests plus the integration tests)
  runs for each mutant.
- Excluded from mutation (config): test code (`**/tests/**`, `*_tests.rs`), `kani_proofs.rs`, `shuttle_tests.rs`,
  `store/conformance/**`, `gateway/test_support.rs`, `store/memory_spike.rs`. They are test or proof harness, not what
  is measured. No mutant was excluded for being logging or formatting; those are in the counts and called out below.
- Result files (kept outside the repository, deleted after this run): `mutants.out/` per module with `missed.txt`,
  `caught.txt`, `unviable.txt`, `timeout.txt`, `outcomes.json` and one diff per mutant.

## Results

Caught means a test failed. Missed means every test passed (the survivor). Unviable means the changed code did not
compile (no information). Timeout means the tests ran past the limit; cargo-mutants counts it as caught, it is listed
apart here (usually a mutant that loops forever, which a test run does notice, but only through the clock).

| Module | Files | Total | Caught | Missed | Timeout | Unviable |
|---|---|---:|---:|---:|---:|---:|
| gateway-policy | gateway/guard.rs, gateway/{policy,checks,scrub,tripwire,crossing}.rs, session/policy.rs | 152 | 139 | 5 | 0 | 8 |
| domain-security | domain/{scope,text,labels,toolguard,credentials,claim_age}.rs | 247 | 234 | 11 | 1 | 1 |
| gateway-claims | gateway/{claims,lease,roles}.rs, gateway/sys_lease.rs, roles.rs, scope.rs | 126 | 90 | 22 | 0 | 14 |
| keys | keys/*.rs | 234 | 136 | 62 | 0 | 36 |
| custody | custody.rs, identity.rs | 115 | 35 | 44 | 2 | 34 |
| store-crypto | store/encrypt.rs, store/sqlite/{seal,connect}.rs | 106 | 68 | 21 | 4 | 13 |
| store-claims | store/sqlite/{claims,leases,credentials}.rs, store/sqlite/api/{claims,credentials}.rs, store/area/{claims,credentials}.rs | 153 | 103 | 34 | 0 | 16 |
| archive | admin/{archive,keys}.rs, store/sqlite/{archive,backup,integrity}.rs | 136 | 55 | 70 | 0 | 11 |
| **All** | | **1269** | **860** | **269** | **7** | **133** |

Total mutants equals the number cargo-mutants listed for these files (1269). Caught plus missed plus timeout plus
unviable equals the total for every row. Caught ratio over viable mutants (caught + timeout over caught + timeout +
missed): gateway-policy 96%, domain-security 96%, gateway-claims 80%, keys 69%, custody 46%, store-crypto 77%,
store-claims 75%, archive 44%.

Two modules (domain-security, store-crypto) were interrupted once (see friction) and finished with `--iterate`; their
rows merge the two runs, the later result winning for a mutant seen twice.

## What the survivors say

- The gateway policy and domain checks (refusal rules, labels, clearance, scrub, credential detection) are well
  tested: 96% and 96%. What survives there is boundaries and the false-positive side of detection (#716, #718, #719,
  #720) and one canary hash (#717).
- The weakest areas are the ones one layer above the store: the admin command layer for archives and keys (#727),
  custody and identity (#724), and the encryption conversion path (#721). Whole-function replacements by `Ok(())`
  survive in `verify_copy`, `restore_key`-adjacent code, `archive_command` and the key commands: the tests exercise the
  store code below them, not the commands.
- Credential expiry (`is_live`, `expires > now`) and the claim blocker graph have unpinned conditions (#726).
- Not ticketed, with reason:
  - `keys/linux.rs`: 22 survivors in code that is not compiled on macOS. The run says nothing about it; it needs the
    same run on Linux.
  - `connect.rs` busy-retry arithmetic (12 survivors in `open_with_timeout`): timing code, not security.
  - `describe` and `Display::fmt` bodies replaced by empty text (several, not counted): pure formatting of messages.
  - `check_opens` (`|` to `^` in the open flags, #721): equivalent. `SQLITE_OPEN_READ_ONLY` (0x1) and
    `SQLITE_OPEN_URI` (0x40) share no bit, so `^` and `|` give the same flags; no test can tell them apart.
  - Trait default bodies in `store/area/*.rs` that SqliteStore overrides: dead today (listed in #726 as a risk for a
    second Store implementation).
  - Equivalent mutants were not separated from real survivors by hand except where a ticket says "close to
    equivalent" (#717, #720). Some other survivors are probably equivalent too; the counts do not remove them.

## Not run, and limits

- Everything listed above was run. Not covered by this run: the other `domain/` files (hook, board, asks, tasks,
  convention, receipt, parked, model, error), `gateway/guard`-adjacent files outside the module table (`transport`,
  `identity`, `subscription`, `listener`, `judge`), `session/` beyond `policy.rs`, `harness/`, `doctor/`, `sync.rs`,
  `anchor.rs`, `codex.rs`, and the other gateway submodules (`admin`, `workers`, `rooms`, `runs`, `presence`,
  `board`, `reading`, `anchors`, `github_anchor`). They are less security central; they were chosen out, not run.
- Linux-only code (`keys/linux.rs`) not exercised, as above; macOS-only code (`keys/macos.rs`) ran, but the real
  Keychain was not touched (tests use temp homes and KLATCH_KEY_DIR; the runner points KLATCH_KEY_DIR at a scratch
  directory).
- A test that fails for an unrelated reason (a timeout of a slow test on a busy machine, a flaky test) counts a mutant
  as caught. The machine was shared with other jobs; timeouts here were 3 times the unmutated time.
- One interleaving risk: between modules a cleanup of the run's own temporary directory ran while the other module's
  copy was possibly mid-test; a test failing from that would be counted caught. It could affect only a mutant that was
  running at that moment.
- A caught mutant shows that some test fails, not that the right test does, and a missed mutant in a function whose
  behaviour is unspecified is not a bug.

## Friction found while measuring (also fixed in the runner)

1. The runner copies the repository with rsync, which restores old modification times. cargo then kept the build of
   the last mutant of the previous module, and the baseline of the next module failed on a stale build. The runner now
   touches the copied sources after each copy.
2. Disk. Free space fell from 60 GB to 23 GB in 2 minutes (about 3 GB per 10 s) while a store-crypto mutant ran (the
   loops in `scrub_and_remove` are the likely cause, or another mutant of that module; the run was killed by the disk
   watchdog and the machine briefly had 0 free). The watchdog polled every 20 s, too slow for that rate. The runner
   now sets `ulimit -f 1048576` so a runaway writer fails at 1 GiB, and the driver polls every 3 s. The disk recovered
   once the processes were killed and their temporary files deleted (the scratch copies and TMPDIR were removed at
   the end). Another agent's benchmark was running on the machine at the same time, so the cause is not proven to be
   this run alone. This is the hazard of #683 again, now with a mutant as its source.
3. `--iterate` was added (`MUTANTS_ITERATE=1`) so a run that was interrupted can continue.
4. A full pass at two modules in parallel took about 3 hours 35 minutes of wall time (12:16 to 15:50, including the
   interruption and restart).

## Tickets

| # | About |
|---|---|
| 716 | crossing `message_label` |
| 717 | tripwire `canary_token` |
| 718 | `credential_kind`, `json_web_token` |
| 719 | toolguard `is_path_claim`, `clip`, `describe`, `judge_tool` |
| 720 | `MAX_PAYLOAD_BYTES`, `LabelChain::default_cap` |
| 721 | store encryption: `verify_copy`, `scrub_and_remove`, `open_dir`, `convert`, `check_opens` |
| 722 | `SqliteStore::init` version gate |
| 723 | keys: bundle member validation, `label_key_name`, `NotFound` guards |
| 724 | custody and identity |
| 725 | gateway roles, scope, lease |
| 726 | claim blockers, credential expiry, cycle notices, dead trait defaults |
| 727 | admin archive and key commands, archive integrity |

No tests were added in this change: the survivors are reported first and each ticket names the missing test, so the
tests can be written red first against the mutant.

# Second run, after wave 1M (#407 rerun)

Run by hand on 2026-11-18 (`date` at the end: Wed Nov 18 01:28 EST; the run started the evening before) at main commit
2c4eaeb ("Merge pull request #772"), which contains the tests of PRs #766, #768, #769, #770 and #772. Same tool
(cargo-mutants 27.1.0), same config and same eight modules as the first run, through `proto/scripts/mutants`. No
production code was touched and no test was added by this change; the runner gained one option, `MUTANTS_ARGS`
(extra cargo-mutants options), to hold back the looping mutants (see below). **This measures the tests, not the code.**

## Before and after

Before is the first run (commit d4d0bba). After is this run. The total changed for three modules because the code changed
between the two commits (gateway-policy 152 to 158, gateway-claims 126 to 137, archive 136 to 133). Columns: total / caught / missed / timeout / unviable.

| Module | Before | After |
|---|---|---|
| gateway-policy | 152 / 139 / 5 / 0 / 8 | 158 / 148 / 1 / 0 / 9 |
| domain-security | 247 / 234 / 11 / 1 / 1 | 247 / 245 / 0 / 1 / 1 |
| gateway-claims | 126 / 90 / 22 / 0 / 14 | 137 / 122 / 0 / 0 / 15 |
| keys | 234 / 136 / 62 / 0 / 36 | 234 / 143 / 55 / 0 / 36 |
| custody | 115 / 35 / 44 / 2 / 34 | 115 / 73 / 6 / 2 / 34 |
| store-crypto | 106 / 68 / 21 / 4 / 13 | 106 / 75 / 13 / 5 / 13 |
| store-claims | 153 / 103 / 34 / 0 / 16 | 153 / 130 / 7 / 0 / 16 |
| archive | 136 / 55 / 70 / 0 / 11 | 133 / 108 / 14 / 0 / 11 |
| **All** | **1269 / 860 / 269 / 7 / 133** | **1283 / 1044 / 96 / 8 / 135** |

Every row sums (caught + missed + timeout + unviable = total). Caught ratio over viable mutants (caught + timeout over
caught + timeout + missed), before to after: gateway-policy 96% to 99%, domain-security 96% to 100%, gateway-claims
80% to 100%, keys 69% to 72% (40 of its 55 survivors are in code not built here), custody 46% to 93%, store-crypto
77% to 86%, store-claims 75% to 95%, archive 44% to 89%. Over all modules: 1052 of 1148 = 92% (before 867 of 1136 =
76%).

The first run's result files were deleted after it, so "which survivors are now caught" is derived from the tickets
(#716 to #727) and from the module counts, not from a diff of two missed lists. By the tickets, all of #716 to #720,
#722, #724 (except the survivors below), #725 and #726 (except the survivors below) are now caught.

## What still survives (96)

Not ticketed anew because an open ticket already names them, or equivalent or not a security function:

- keys, 55 survivors. 40 are in `keys/linux.rs`, which is listed by cargo-mutants but not built on macOS (the tests
  that would catch them do not run here): this run says nothing about them; they need the same run on Linux. 4 in
  `keys/macos.rs` (the two `ERR_SEC_ITEM_NOT_FOUND` match guards in `get` and `delete`, and `describe` replaced by
  text) and 1 in `keys/bundle.rs:147` (`store.is_none()` guard in `Bundle::read`) are the remaining items of the open
  #723. 10 more are `describe` and `Display::fmt` bodies replaced by empty text or "xyzzy": formatting only, not
  security (listed in the first run too).
- archive, 14 survivors, all in the area of the open #727 (the archive commands and archive integrity):
  `admin/archive.rs` `archive_room` (`>` at line 121 three ways, `+=` at 123), `settle_after_failure` replaced by
  `()`, `finish` (`==` at 149); `store/sqlite/archive.rs` `list_archives` and `archive_files` NotFound guards,
  `archive_before_hooked` (`==` at 314); `store/sqlite/integrity.rs` `open_archives` (replaced by `Ok(vec![])` and
  `==` at 120) and `check_store` (replaced by `Ok(vec![])`, `Ok(vec![String::new()])`, `Ok(vec!["xyzzy".into()])`).
  `check_store` returning an empty list is the important one: a corrupt store would be reported clean. #727 stays
  open; **it is not closed by this rerun**.
- store-crypto, 13 survivors plus 5 timeouts: `check_opens` `|` to `^` is **equivalent** (`SQLITE_OPEN_READ_ONLY` 0x1
  and `SQLITE_OPEN_URI` 0x40 share no bit; first run said the same). The other 12 survivors and the 2 timeouts
  (`%` replaced in the delay) are in `connect.rs` `open_with_timeout` and its busy test: busy-retry timing, not
  security (first run's reasoning). The 3 timeouts in `scrub_and_remove` are discussed below. Every function #721
  names (`verify_copy`, `open_dir`, `convert`, `scrub_and_remove`) now has its mutants caught or timed out.
- custody, 6 survivors: 4 are in `BrokenKeys` (`put` and `delete` replaced by `Ok(())`, `describe` replaced), the
  stand-in used when the key bundle is unusable; `custody.rs:186` `next != key` replaced by `true` in `open_keyed` is
  **equivalent in effect** (when the pending key equals the current key, opening with it fails the same way and the
  original error is returned). `identity.rs:119` `<` to `<=` is a new ticket (#801). 2 timeouts are `next_name`
  replaced by empty text or "xyzzy" (a key name that collides with itself loops until the clock).
- store-claims, 7 survivors: 6 are default bodies of the `ClaimStore` and `CredentialStore` traits that
  `SqliteStore` overrides, dead today (named as a risk for a second Store implementation in the first run and #726);
  `claims.rs:281` `&&` to `||` in `cycle_notices` is a new ticket (#802).
- gateway-policy, 1 survivor: `checks.rs:87` `identifier` replaced by `true`; its security caller is the permission
  mode check in `presence.rs`. New ticket #800.
- domain-security: 0 survivors; 1 timeout (`text.rs:71` `-=` to `/=` in `trim_slashes`, a loop that does not end).
- gateway-claims: 0 survivors.

## The scrub_and_remove loop mutants

The six mutants of `scrub_and_remove` were run last, alone, in a fresh copy, with the runner's `ulimit -f` (1 GiB per
file) and the disk watchdog (polled every 3 s; kill below 30 GB free; 60 GB free was required to start). Free space
stayed at 74 to 78 GB for the whole run: nothing grew without end, so the limit and the loop bound held. Results:
`Ok(())`, `>` to `<` and `-=` to `+=` caught; `>` to `==`, `>` to `>=` and `-=` to `/=` timed out (they loop; a timeout
counts as caught). The disk hazard of the first run (#683) did not repeat.

## Tickets from this run

| # | About |
|---|---|
| 800 | `checks::identifier` replaced by `true` survives (permission mode validation) |
| 801 | `ensure_session_member` suffix growth bound `<` to `<=` |
| 802 | `cycle_notices` holder condition `&&` to `||` |

Open from the first run and still correct: #723 (keys), #727 (archive commands and integrity).

## Limits of this run

- Not run, as before: the other `domain/` files, `transport`, `identity` beyond what `custody` covers, `subscription`,
  `judge`, `session/` beyond `policy.rs`, `harness`, `doctor`, `sync`, `anchor`, and the other gateway submodules.
- `keys/linux.rs` was listed (40 survivors) but not built on macOS, so those figures are not evidence about Linux.
  The real Keychain was not touched (`KLATCH_KEY_DIR` points at a scratch directory).
- The first run's missed list was not kept, so the "now caught" statement rests on counts and tickets, and the total of
  each module differs a little because the code changed between the two commits.
- A caught mutant shows that some test fails, not the right one; an equivalent mutant is counted as a survivor unless
  named above. Timeouts depend on the machine; two modules ran at once on a shared machine.
- Friction: the first attempt failed with all-zero counts because a long scratch path as TMPDIR broke a unix socket
  test (`path must be shorter than SUN_LEN`) in the unmutated baseline, so no mutant ran; the runner reports exit 4 in
  that case. TMPDIR must be short (here `/private/tmp/mra93`). The mutex was held by another agent for a while before
  the run could start.

# Third run, store-crypto only, with the config applied (#2293)

Found by the #1602 builder (PR #2292): cargo-mutants reads `.cargo/mutants.toml` from the workspace root `proto/`, not
`proto/klatch`, so the settings file (test code excluded, the timeout multipliers) was not applied by `proto/scripts/mutants`
before `--config .cargo/mutants.toml` was added. **The first run (2026-11-17) and the second run (2026-11-18) above therefore
predate the fix and probably ran without the config** (test modules mutated, default timeouts); their counts may not mean what
the config says. This section is the first run of a module with the config applied. The other seven modules have not been
re-run yet; their rows above stay as recorded and carry this caveat until they are.

Run by hand on 2026-12-06 (started 08:14 PST, a few hours of wall time on a loaded machine) at main commit d56f6d7d, cargo-mutants
27.1.0, `proto/scripts/mutants store-crypto` with `TMPDIR=~/.km/t` and `MUTANTS_DIR=~/.km` (two earlier attempts the same morning
ran zero mutants because the baseline failed: `TMPDIR` plus the runner's `klm.XXXXXX` suffix must be at most 58 bytes, see #2296).
The real Keychain was not touched. **This measures the tests, not the code.**

| Module | Total | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| store-crypto (second run, no config) | 106 | 75 | 13 | 5 | 13 |
| store-crypto (this run, config applied) | 159 | 104 | 23 | 8 | 24 |

Caught or timed out of the viable mutants: 112 of 135 = 83% (second run: 80 of 93 = 86%). The total grew from 106 to 159 because
the code grew and the config now excludes test code from the mutated set only; the two rows are not a like for like comparison.

## What survives (23)

- `store/encrypt.rs` `check_opens`, `|` to `^` (375): **equivalent**, as recorded in the second run (`SQLITE_OPEN_READ_ONLY` and
  the other flag bits do not overlap, so `|` and `^` give the same value).
- `store/encrypt.rs` `scrub_if_present` (348, 352): 5 survivors (the function replaced by `Ok(())`, a deleted `!`, and the
  `!side.exists()` guard made always true, always false or negated). No test notices that the side file is not scrubbed.
- `store/encrypt.rs` `leave_write_ahead_mode` (199): `>=` to `<`.
- `store/sqlite/connect.rs` `open_with_timeout` (57 to 61): 15 survivors, the backoff arithmetic and the deadline guard
  (`< deadline` to `true` or `<=`, `<<` to `>>`, every `%`, `+` and `*` of the jittered delay, `+=`). These change how long a
  contended open waits, not whether it opens; a test would have to measure the wait.
- `store/sqlite/connect.rs` `read_growth` (96): `==` to `!=`.

Each non-equivalent survivor is a ticket or a new test; they are in #2303 rather than fixed here.

# Fourth run, custody, with the config applied (#2293)

Second module re-run with the config applied. Run by hand on 2026-12-06 (started 14:17 PST, about four and a half hours on a machine
shared with the M0 benchmark, at `nice -n 19`) at main commit 3978f44f, cargo-mutants 27.1.0, `proto/scripts/mutants custody` with
`TMPDIR=~/.km/t` and `MUTANTS_DIR=~/.km` (the TMPDIR limit is 47 bytes, see #2296). The real Keychain was not touched.
**This measures the tests, not the code.**

| Module | Total | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| custody (this run, config applied) | 184 | 127 | 12 | 6 | 39 |

Caught or timed out of the viable mutants: 133 of 145 = 92%.

## What survives (12), and what times out (6)

- `member/custody.rs` `BrokenKeys::describe` (107): replaced by `""` or `"xyzzy"`. A test double's label; no test reads it.
- `member/custody.rs` `backup_before_migration` (201): the `AlreadyExists` guard made always true or always false, and `==` to `!=`.
  No test makes the backup name collide.
- `member/custody.rs` `open_keyed` (291): the `next != key` guard made always true. No test has a rotation whose promoted key
  equals the current key.
- `member/custody.rs` `opens_encrypted_store` (318): the function replaced by `true`, and each `&&` to `||` (3 survivors).
  No test shows that a missing, empty or plaintext store is refused by this check.
- `member/identity.rs` `peer_runs_claude_code` (287): replaced by `true` or `false`. No test depends on its answer.
- Timeouts (`next_name` 112 twice, `refuse_unconsented_plaintext` 164 twice, `ensure_session_member` 146 and 147 twice): the
  mutant made the loop or the check spin until the timeout multiplier killed it. Counted as caught.

The survivors were ticketed in #2312 and handled afterwards (PRs #2315, #2316, #2317), each test checked by applying the mutant by hand
(a targeted cargo-mutants run was not usable: its baseline hit a load-sensitive flake, #2314, and with `--lib` it timed every mutant out):

- `opens_encrypted_store` (4 survivors): covered by a test, killed on each mutant tried.
- `backup_before_migration` (3 survivors): covered by two tests (a name collision, an unwritable directory).
- `peer_runs_claude_code` (2 survivors): covered by two child-process tests.
- `open_keyed` guard `next != key` made always true: **equivalent**. With equal keys the second open fails as the first did and the
  first error is returned.
- `BrokenKeys::describe` (2 survivors): **unreachable**. Every message that names the source calls `get` first and `BrokenKeys::get`
  always errors.

The custody run itself has not been repeated after these tests; it is queued with the other modules.

# Fifth run, keys, with the config applied (#2293)

Third module re-run with the config applied. Run by hand on 2026-12-06 (started 20:46 PST, about seven hours at `nice -n 19`, the machine
otherwise idle) at main commit 2a82e2b0, cargo-mutants 27.1.0, `proto/scripts/mutants keys` with `TMPDIR=~/.km/t`, `MUTANTS_DIR=~/.km` and
`MUTANTS_MIN_FREE_GB=30` (the machine had 37 GB free and the guard asks for 40; a run needs 1 to 2 GB). The real Keychain was not touched.
**This measures the tests, not the code.**

| Module | Total | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| keys (this run, config applied) | 356 | 250 | 35 | 7 | 64 |

Caught or timed out of the viable mutants: 257 of 292 = 88%.

## What survives (35), by file

- `keys/bundle.rs` (18): the arithmetic of the file layout in `Bundle::write` (lines 115 to 122, 15 survivors), the InvalidData arm of
  `Bundle::read` (180), and the `BundleKeys::describe` label (268, 2).
- `keys/key.rs` (9): `open_secret_file` flag `|` to `^` (65, 2; the flag bits do not overlap, so probably equivalent), `is_symlink_refusal`
  (71, 3), `read_secret` `<` to `<=` (117) and the Interrupted guard (121, 3).
- `keys/source.rs` (4): the `MemoryKeys::describe` and `FileFirst::describe` labels (82, 124).
- `keys/file.rs` (3): the InvalidData arm of `read_key_file` (47) and the symlink guard of `FileKeys::get` (89, true or false).
- `keys/linux.rs` (1): `unhex` `|` to `^` (295; probably equivalent).
- Timeouts (7, counted as caught): the NotFound guard of `FileKeys::get` (88, 2), `Key::expose` replaced by a leaked constant (34, 2),
  `check_name` (47, 48, 51).

The survivors were ticketed in #2322 and handled afterwards. All 35 were applied by hand against `cargo test -p klatch --lib keys::` on
macOS (a targeted cargo-mutants run needs a passing baseline, #2314): the new tests fail on 32, and the other 3 survive as expected.

- `Bundle::write` layout arithmetic (15): covered. The text is now built by `Bundle::text`, and a test checks that the spare room of the
  buffer is the same for every bundle (a buffer that grows leaves an unwiped copy of its first part, #2248).
- `Bundle::read` and `read_key_file` InvalidData arms (2): covered by an over-long bundle and an over-long key file.
- `is_symlink_refusal` and the symlink guard of `FileKeys::get` (5): covered. The earlier link tests looked for "symbolic link", which
  the system's own error text for a refused link also holds.
- `read_secret` `<` and the Interrupted guard (4): covered with a scripted reader.
- `describe` of `BundleKeys`, `MemoryKeys` and `FileFirst` (6): covered by tests of the labels.
- `open_secret_file` `|` to `^` (2): **equivalent**. `O_NOFOLLOW`, `O_NONBLOCK` and `O_CLOEXEC` share no bit, on macOS or Linux.
- `keys/linux.rs` `unhex` `|` to `^` (1): **equivalent**. A shifted nibble has no low bits set and the other nibble is at most 15.

The keys run itself has not been repeated after these tests, so the counts above are the ones from before them.

# Keys re-run after those tests (#2322, 2026-12-15)

389 mutants: 302 caught, 71 unviable, 9 missed, 7 timeouts.

- `create_temp` `AlreadyExists` guard (3): tests added (#2915).
- `older_copy_place` default text (2): test added (#2917).
- `unhex` `|` to `^` (`keys/bundle.rs`, `keys/linux.rs`, 2) and `open_secret_file` `|` to `^` (`keys/key.rs`, 2): **equivalent**, now
  left out by `exclude_re` in `klatch/.cargo/mutants.toml` (#2916). `|` and `^` differ only where both operands have a bit set. In
  `unhex` one operand is a nibble shifted left by 4 (low four bits zero) and the other is at most 15; in `open_secret_file`
  `O_NOFOLLOW`, `O_NONBLOCK` and `O_CLOEXEC` share no bit, on macOS or Linux.
- Timeouts (7): #2918.

## Where the re-run stands (#2293)

Re-run with the config applied: store-crypto (third run), custody (fourth), keys (fifth). Still on the earlier, probably unconfigured runs:
gateway-policy, domain-security, gateway-claims, store-claims, archive. #2293 stays open until they are redone, one module at a time.
Friction recorded: the disk guard of `proto/scripts/mutants` (40 GB free) stops a run on a machine that has 37 GB; a baseline that includes
a load-sensitive integration test fails and runs zero mutants (#2314).

# Sixth run, archive and part of gateway-policy, with the config applied (#2293)

Run by hand on 2026-12-16 and 2026-12-17 (PST), cargo-mutants 27.1.0, macOS. The real Keychain was not touched. **This measures
the tests, not the code.**

How it was run, which differs from the earlier runs:

- 2026-12-16, `archive`, 154 of 188 at e97540f6 with `cargo test` (133 caught, 5 missed, 2 timeouts, 14 unviable).
- 2026-12-17, at fc92bfe2, with `--test-tool nextest` (as the gate runs tests), in `--shard` pieces through `proto/scripts/build-slot`.
  The rest of `archive`, and everything that run had not counted as caught or unviable, was run with `--iterate`.
- The 2026-12-17 shards of `gateway-policy`, and the first of the two-part `archive` shards, ran the library tests only
  (`--cargo-test-arg=--lib`). A mutant caught there is caught by the suite. A mutant missed there was not necessarily missed by the
  integration tests. The `admin` modules are in the binary, so the library tests cannot catch their mutants; all of them that
  survived that shard were run again on the whole suite.

| Module | Total | Measured | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|---|
| archive | 188 | 188 | 164 | 5 | 0 | 19 |
| gateway-policy (partial) | 284 | 126 | 106 | 8 | 0 | 12 |

The `archive` row takes the latest result of each mutant listed at fc92bfe2. The two timeouts of 2026-12-16
(`store/sqlite/archive.rs` `archives_to_rekey` and `archive_files`) were caught on the re-run.

`gateway-policy` measured: `gateway/guard.rs` (27 of 27), `session/policy.rs` (17 of 17), `gateway/crossing.rs` (82 of 92).
Not run: the other 10 of `crossing.rs`, `gateway/policy.rs` (50), `scrub.rs` (16), `tripwire.rs` (39), `checks.rs` (43).

## Survivors

- `admin/keys.rs` `action_name` replaced by `""` or `"xyzzy"` (2): **equivalent in effect**. The name goes only to the guard of a
  throwaway in-memory gateway, `RequireHuman(AllowAll)`, which decides on the principal alone and records nothing.
- `admin/keys.rs` `add_label_seal`, `files > 0` to `==`, `<`, `>=` (3): tests now assert when the line about sealed archive files is
  printed and when it is not.
- `gateway/crossing.rs` (8, missed by the library tests; all now have a test that fails on the mutant): `release_crossings` recording a
  refused release; the `DRAIN_LIMIT` bounds of `release_pending` (`<` to `<=` twice, `&&` to `||`); `name_may_cross` (`&&` to `||`,
  any canary of another room kept the source room's name out); `category_of` (3 match guards).

Each new test was checked by applying the mutant by hand; the mutation run was not repeated after them, so the counts are from
before the tests.

## Where the re-run stands (#2293), 2026-12-17

Done with the config applied: store-crypto, custody, keys, archive. Partial: gateway-policy (126 of 284). Not started: the rest of
gateway-policy, gateway-claims (277), store-claims (331), domain-security (769). Totals are `proto/scripts/mutants --list` at fc92bfe2.


# Seventh run, more of gateway-policy (#2293)

Run by hand on 2026-12-17 (PST) at main commit 4fc94cb5, cargo-mutants 27.1.0, macOS, with `--test-tool nextest`,
`--shard k/8 --sharding slice` over `gateway/{policy,scrub,tripwire,checks}.rs` (148 mutants), through
`proto/scripts/build-slot`, library tests only (`--cargo-test-arg=--lib`). Shards 0, 1 and 2 ran; the run was then
stopped to reduce load on the machine. The real Keychain was not touched. **This measures the tests, not the code.**

The config is applied: `--list` gives 437 mutants for `keys` with `--config .cargo/mutants.toml` and 441 without it
(`exclude_re`). For gateway-policy, domain-security, gateway-claims and store-claims the listed counts are the same
with and without it (284, 769, 277, 331), because their file globs name no excluded file; for them the config changes
only the timeout limits.

| Run | Total | Caught | Missed | Timeout | Unviable |
|---|---|---|---|---|---|
| shards 0 to 2 of 8 | 57 | 55 | 0 | 0 | 2 |

That is all 50 mutants of `gateway/policy.rs` and 7 of the 16 of `gateway/scrub.rs`. No survivors.

## Where the re-run stands (#2293), after the seventh run

- Done with the config applied: store-crypto, custody, keys, archive.
- gateway-policy: 183 of 284 (161 caught, 14 unviable, 8 missed by the library tests, which are the `crossing.rs`
  survivors of the sixth run and have tests now). This adds runs from two commits (fc92bfe2 and 4fc94cb5).
- Not run in gateway-policy (101): 10 of `gateway/crossing.rs`, 9 of `gateway/scrub.rs`, `gateway/tripwire.rs` (39),
  `gateway/checks.rs` (43). `crossing.rs` changed between the two commits, and which 10 were left out was not kept, so
  run the whole file again.
- Not started: gateway-claims (277), store-claims (331), domain-security (769).
