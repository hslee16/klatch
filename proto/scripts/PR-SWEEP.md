# PR sweep

`proto/scripts/pr-sweep` runs ONE pass over `pr-ledger` and takes the next step on every PR that has one, so a green PR does not sit unmerged until someone remembers (#702, #706). Run it in a loop to keep it standing.

## Run it

```
proto/scripts/pr-sweep --dry-run     # print what it would do; changes nothing
proto/scripts/pr-sweep               # one real pass
proto/scripts/pr-sweep --bench-ledger FILE   # keep the benched-PR list somewhere else
proto/scripts/pr-sweep --budget-floor 1500   # skip the pass (exit 0, with a message) when fewer than 1500 API calls are left
proto/scripts/pr-sweep --batch [--max N]     # land several PRs per integration (see Batch mode below)
```

Use a clone or worktree that nobody else is editing in: integrating switches that checkout to a throwaway branch `alee/integ-N` (it refuses a dirty tree). Needs `gh` logged in, `python3`, and `cargo` (it adds `$HOME/.cargo/bin` to PATH itself; it never prints the environment).

The bench ledger defaults to `$TMPDIR/pr-sweep-bench.json`. A fresh ledger makes every recently merged PR show as `merged-not-benched`, so the first real pass would bench them all; seed it first with `python3 -I proto/scripts/pr-ledger --record-bench N --bench-ledger FILE` for the PRs already benched.

## What it does, per stage

| Stage | Action |
| --- | --- |
| checks-cancelled | `pr-ledger --rerun-cancelled PR` |
| ready | re-checks live that every check is green on the latest head and the PR is mergeable; if behind, integrates main first and waits for green on the new head; merges with `gh pr merge PR --merge --match-head-commit SHA`; runs `cargo run -q --release -p klatch-bench` (must say "N passed, 0 failed") and records it with `--record-bench`; closes the linked ticket if still open |
| behind, conflict | merges origin/main into the PR branch on `alee/integ-N` (conflicts in DESIGN.md, CHANGELOG.md, VERSIONING.md, scenarios `mod.rs` keep both sides, DESIGN items sorted by number; new design items are fragments in `design/items/` (#807), so a DESIGN.md conflict is now rare, but PRs that still append a numbered item keep resolving this way), runs the gate, pushes to the PR's own branch |
| merged-not-benched, merged-open-ticket | bench and record; close the ticket |
| checks-red, code conflict, no ticket, stuck over 3 h, abandoned, failed gate or bench | not touched; one lobby message via `pr-ledger --post --only` names them (only when the list changed; a list counts as posted only once klatch took it, so a failed post is a failed call and the next pass tries again, #2405) |

It exits 0 with one summary line (`nothing needs a step` when there is nothing to do).

## Batch mode (#852)

```
proto/scripts/pr-sweep --batch --dry-run   # print the plan: which PRs, which dropped and why; changes nothing
proto/scripts/pr-sweep --batch [--max N]   # default N is 6, minimum 2
```

One at a time, every merge makes every other ready PR fall behind, so a queue of 10 takes hours. `--batch` lands several PRs per integration. The human's rule (2026-11-18): no merge conflicts before merges.

1. **Candidates**: PRs at stage `ready` or `conflict` with a linked ticket and every check green on their own head, in PR-number order. Up to three times `--max` are looked at, and the pre-check below stops once `--max` PRs survive, so PRs dropped for a code conflict do not use up slots (#854). A conflict only counts when it is in a docs file the resolver handles (DESIGN.md, CHANGELOG.md, VERSIONING.md, RESEARCH-NOTES.md, scenarios `mod.rs`).
2. **Pre-check**: the sweep builds a throwaway branch `alee/batch-TIMESTAMP` from `origin/main`. Before each candidate touches it, `git merge-tree --write-tree --name-only` (needs git 2.38 or newer; it only writes objects) says which files would conflict, first against `origin/main`, then against the branch so far. A conflict in any non-docs file drops the PR BEFORE it is merged: it is reported, posted via `pr-ledger --post --only`, and never merged. Two PRs that conflict with each other: the lower number stays, the higher is dropped. A head that moved since it was seen green is dropped too. The survivors are added with a real `git merge` of `refs/pr-sweep/N` (fetched with `--no-prune`); docs conflicts keep both sides; a merge that still conflicts is aborted and the PR dropped.
3. **Fewer than 2 survivors**: nothing is batched; the one-at-a-time path takes over for the survivors.
4. **Gate once** on the combined branch. If it fails the sweep says `batch gate failed`, pushes nothing, and the next pass takes that same set one at a time (the failed set is remembered in `$TMPDIR/pr-sweep-batch-failed`; a different set batches again). Bisecting is out of scope.
5. **One pull request** `Batch: #A #B #C` is opened from the pushed batch branch. Its body lists the PRs and copies each one's `Closes`/`Fixes`/`Resolves`/`Refs` lines, so tickets still close, and ends with the Generated-with line. The sweep waits for BOTH checks green on that head, then merges with `gh pr merge --merge --match-head-commit SHA`. If main moved (the existing is_behind rule) it merges main into the batch branch, re-gates, pushes and waits again, always merging the new head; a code conflict with main closes the batch PR with a comment and posts every included PR.
6. **After the merge**: each included PR's head is checked with `git merge-base --is-ancestor HEAD origin/main` and a REST read. GitHub normally marks them merged on its own; a PR still open after a short wait whose head is in main gets the comment `merged via #BATCH` and is closed with REST (`PATCH state=closed`). A still-open PR whose head is NOT in main is never closed, it is posted. Then the bench runs once (must say `N passed, 0 failed`), every included PR is recorded as benched, `merged: #N` is posted for each, the tickets the PRs close (Closes/Fixes/Resolves only) are closed, and one lobby summary is posted.

Safety rules stay: only PRs green on their own head, no force-push, no push to main (only `alee/batch-*` and a PR's own branch are pushed), no `git merge` on main, one sweep at a time via the lock, a real failure is never rerun.

If a pass dies with its batch PR still open (checks not green in time), the next pass sees the open `alee/batch-*` PR, starts no new batch, leaves the PRs listed in its body alone, and lands the batch PR the ordinary way (the included PRs are then benched one by one as `merged-not-benched`).

`--dry-run` fetches refs only (`refs/pr-sweep/*`, `origin/main`); it never switches branches, merges, commits, pushes, opens a PR or posts. It checks each candidate against main and against the earlier survivors in pairs.

## When a call fails (#754, #756)

- Every `gh` call has a 60 s timeout and two retries (a hung call once stalled a pass for 33 minutes). A rate limit (HTTP 403, "rate limit") is not retried.
- A call that still fails, or a ledger that failed, makes the pass incomplete: the sweep prints `N call(s) failed, pass incomplete` (and `GitHub API rate limit exhausted; resets at TIME` for a rate limit) and exits 1. It never prints `nothing needs a step` after a failure, and a PR whose checks could not be read is never treated as "not green".
- `--budget-floor N` reads `gh api rate_limit` (it costs no call) and skips the pass with exit 0 when fewer than N calls are left. Use 1500 in the loop.
- A lock held by a live pid for over 30 minutes is reported as `held the lock for N minutes ... it may be hung: kill -9 PID` and the sweep exits 3, so the loop line shows it. The next pass takes the lock once that pid is gone.
- `pr-ledger` makes few calls per PR: the open and recently merged lists once each, one check-runs call per open PR that is not a draft, the pull itself only for a PR whose checks are all green (for its mergeable state), and the ticket only for a merged PR. Agents poll it at most every 3 minutes with `--budget-floor 1000` (AGENT-PR-RULES.md).

## What it never does

- Act on a pull request whose head is not a branch of this repository (#2403). The repository is public and forkable, and
  the gate runs the code of the tree it merged. A fork PR, or one whose head repository is unknown (a deleted fork), is
  never fetched, checked out, built, gated, merged, batched, rerun or pushed: `pr-ledger` lists it as `fork`, and the
  sweep asks GitHub again for itself before any step, then holds and posts it. A head branch that is `main` or not a
  plain name is refused the same way, and the push names `refs/heads/<branch>`. A human reviews such a PR on GitHub.
- Merge a PR whose checks are not all green on its latest push (the merge is pinned to the head it saw green), or one that is conflicted or has no ticket.
- Rerun a real failure (only `cancelled` jobs, which never ran).
- Force-push, push to main, or run `git merge` while on main.
- Overlap with itself: a lock directory `$TMPDIR/pr-sweep.lock` holds the pid of the running sweep; a second sweep exits at once. A lock whose pid is gone is taken over. Taking or taking over the lock happens under a kernel lock on `$TMPDIR/pr-sweep.lock.flock` (that file stays), so two sweeps never both take it (#3018).
- Touch a PR the code cannot merge cleanly: a code conflict aborts the merge and the PR is posted.

The recorded human reading on #706 is that a green PR may be merged without a per-PR prompt under the standing rule (every check on the latest push green). Keep that gate strict.

## Run it as a loop

In a Claude Code session, in the clone it should use:

```
/loop 10m proto/scripts/pr-sweep --budget-floor 1500
```

Each tick is one pass. Run `--dry-run` first and read the output before switching the loop on.

To batch, the coordinator changes the loop line to `/loop 10m proto/scripts/pr-sweep --batch --budget-floor 1500` once a `--batch --dry-run` plan looks right. Rows that are not candidates (cancelled reruns, merged-not-benched, red, no ticket) are handled as before in the same pass.

## Tests

Files marked `merge=union` in `.gitattributes` (#1065: the `mod x;` registries) are merged by git itself, in the sweep's real `git merge` and in the `git merge-tree` pre-check, so they never reach the docs resolver; the resolver and its docs list stay as the fallback for the files git cannot union (DESIGN.md, CHANGELOG.md, and two edits of one line of the others). GitHub ignores the attribute, so a PR can show `dirty` there and merge cleanly here.

`proto/scripts/test-sweep.sh` (run by the gate) drives the sweep with a fake `gh`, `git`, ledger, gate and bench on PATH; nothing touches the network or a real repo.

## GitHub watcher: webhooks instead of polling for awareness (#1329)

`proto/scripts/gh-watch` turns GitHub events into one-line notes in a log file the coordinator can `tail -F` (for example with the Monitor tool), so awareness no longer waits for the next sweep pass. It is read-only: it never calls `gh` or the GitHub API, and merges, labels, comments, pushes and closes nothing (a test asserts that the receiver has no `gh` call and no HTTP client). The sweep still acts; the watcher only tells.

### Setup (the human runs two commands)

`proto/scripts/gh-watch forward-command` only prints them (it runs nothing); an agent must never run them, because they need your `admin:repo_hook` scope and a token:

```
gh auth refresh -s admin:repo_hook
gh webhook forward --repo=hslee16/klatch --events=pull_request,check_run,workflow_run,push,issues,issue_comment \
  --url=http://127.0.0.1:8787/hook --secret "$(cat ~/.local/state/klatch-gh-watch/secret)"
```

Before the second, create the secret file once (printed by `forward-command` too): `(umask 077; mkdir -p DIR; python3 -c 'import secrets; print(secrets.token_hex(32))' > DIR/secret)`. The receiver refuses a secret file that is missing, empty, owned by someone else or readable by group or others, and it reads the secret only from that file (never the environment, an argument or stdin). `gh webhook forward` takes the secret only as `--secret VALUE`, so it is visible in `ps` to your own user while it runs; that is the forwarder's limit, not the receiver's.

Durable way (#1343): run both under launchd so they outlive Claude Code sessions (background tasks are owned by the Claude Code process and die with it, and nothing restarts them on a reboot or `--resume`). `proto/scripts/gh-watch install-launchd` PRINTS two LaunchAgent plists (`dev.klatch.gh-watch-receiver`, `dev.klatch.gh-watch-forwarder`) with absolute paths, `RunAtLoad`, `KeepAlive` and a 30 second `ThrottleInterval`, logs in the state dir, plus the `launchctl bootstrap gui/$(id -u) PLIST`, `launchctl print` and `launchctl bootout` commands. It writes nothing, runs no `launchctl` and no `gh`; you save the plists under `~/Library/LaunchAgents` and run the commands. To keep a feed (#1404) across restarts, add `--klatch-bin /absolute/path/klatch --feed-room feed` (and `--feed-rate N`, 1 to 600) to `install-launchd` (or to `gh-watch-supervise`): they go into the receiver's plist or unit only, never the forwarder's, and are checked as the receiver checks them (the room must be named `feed`, `--klatch-bin` is needed with it and must be an absolute path without spaces), so a plist that would not start is never printed (#1729). To make the durable receiver hold the `watch:gh` claim (#1682) pass the whole set: `--klatch-bin PATH --klatch-home DIR --as-member NAME --room ROOM`. Decision (#1682): explicit options, never read from the environment, so the printed plist is reviewable and a shell variable cannot change it silently. They go into the receiver's program arguments and an `EnvironmentVariables` `KLATCH_HOME` entry (a `Environment=KLATCH_HOME=` line in the systemd unit), never the forwarder's. `--klatch-bin` must be an absolute path to an executable file, `--klatch-home` an absolute path that is not `~/.klatch` or inside it (the status room is an isolated store, never your own), the names plain, and `--klatch-bin` needs the other three (the receiver refuses to start with some of them). Nothing is added when they are not given, so today's output stays byte for byte. The claim lines in `gh-watch.log` include a `not held: another holder has it` ALERT, written when a receiver whose claim start failed is later refused (it is not a loss, the claim was never held). No plist holds the secret: the receiver reads the mode-0600 secret file, and the forwarder job runs `proto/scripts/gh-watch-forward`, a small reviewed script that refuses to run unless the secret file exists with mode 0600, never prints the secret, and ends by exec of `gh webhook forward ... --secret VALUE` (its only `gh` call; the secret stays visible in `ps` to your own user, a documented limit of #1333). Everything is loopback only. `gh-watch install-launchd --systemd` prints the same as two systemd user units for Linux. `gh-watch status` also prints whether each launchd job is loaded (read-only `launchctl print`, skipped where `launchctl` is missing); those lines do not change its exit code.

Fallback, when you do not want launchd: run the receiver detached (state dir `~/.local/state/klatch-gh-watch`, never `~/.klatch`; override with `--out-dir` or `GH_WATCH_DIR`):

```
nohup proto/scripts/gh-watch serve > ~/.local/state/klatch-gh-watch/serve.out 2>&1 &
tail -F ~/.local/state/klatch-gh-watch/gh-watch.log
```

Stop the receiver with `kill -9 PID` (the pid is in `gh-watch.pid` in the state dir); with the watcher claim on (below), `kill -TERM` of the `serve` wrapper is the clean stop that releases it, and `kill -9` leaves it to lapse. `proto/scripts/gh-watch selftest` runs the fixture tests; they use hand-written payloads and a receiver on an ephemeral loopback port.

To also post each note to a klatch room, add `--klatch-bin /path/to/klatch --as-member NAME --room ROOM` (optionally `--post-min ALERT`). The post is `KLATCH_NAME=NAME klatch post ROOM LINE` with whatever `KLATCH_HOME` the caller has, so start it with the isolated factory store's home (FACTORY.md), never the live store. The steps for making that sender a verified member (a human-issued credential for `gh-watch`, #1337) are in DOGFOOD.md section 10; `proto/scripts/status-room-plan` prints them. The wiring above still posts as a typed name until that is built.

### Posting as a verified member (#1337)

A typed `--as-member` name is an unverified label, and klatch refuses a typed `KLATCH_NAME` on top of a credential bundle, so a verified gh-watch member needs its own path. After the human issues the gh-watch credential (the runbook in DOGFOOD.md, section 10; an agent never issues one), pass `--identity-file PATH` instead of `--as-member` to `gh-watch serve`, `gh-watch ensure`, `gh-watch install-launchd` and `gh-watch-supervise` (with `--klatch-bin` and `--room`; `--klatch-home` for `install-launchd`).

- **What the receiver does:** every klatch call it makes (each post and the claim) runs with `KLATCH_IDENTITY_FILE=PATH` in the environment of that call only, and without `KLATCH_NAME`. The path is never in the receiver's own environment (`GH_WATCH_IDENTITY_FILE`, how a plist hands it over, is removed at start, and so is a stray `KLATCH_IDENTITY_FILE`), never in the arguments of the klatch call and never written to `gh-watch.log`, a refusal or the supervisor log. The bundle is never read by gh-watch: it stays in its file.
- **The file is checked at start and again before each call:** a regular file (not a symlink), mode exactly 0600, owned by this user, outside any git repository (no `.git` in any parent), not under `~/.claude` (an agent reads that tree), an absolute path. A file that stops qualifying later (a `chmod`, a move into a repo) posts nothing and logs one `ALERT identity file refused, posting nothing: REASON` (no path in it). `--identity-file` with `--as-member` is refused as mutually exclusive, and it needs `--klatch-bin` and `--room`.
- **`install-launchd`:** the receiver's plist (or unit) gets one `EnvironmentVariables` entry `GH_WATCH_IDENTITY_FILE` holding the path, and no `--as-member`; it holds nothing secret, the bundle stays in the file. The file is checked as above before anything is printed. The forwarder's plist never carries it.
- **Self check (decision):** the receiver does not call `klatch who` and wait for `credentialed`; it logs one INFO line at start telling you to run `klatch who ROOM` with the file in `KLATCH_IDENTITY_FILE` and look for the member as `credentialed` (the path is not in the line). Run it once after installing: `KLATCH_HOME=... KLATCH_IDENTITY_FILE=PATH klatch who factory-status`. A post by a member that is not credentialed would still be accepted by klatch as an unverified one, so look before trusting the board.
- **The claim:** the holder is the credential's member name, not `MEMBER.PID`, so a second receiver with the same credential is not refused by the claim (the port still allows one receiver). `gh-watch-supervise --identity-file PATH` therefore treats any holder of `watch:gh` in the room as the receiver's (the same store-you-trust limit as the holder match).
- **Tests:** `proto/scripts/test_gh_watch_identity.py` (a fake klatch that records its argv and environment, a made-up bundle in a temporary directory, no real credential, no store) and the identity cases of `test-gh-watch-supervise.sh`.

### The watcher claim (#1338)

With `--klatch-bin`, the receiver holds a named claim `watch:gh` in the room it posts to (the isolated status room, with the `KLATCH_HOME` the post already uses). Any session then sees the watcher in `klatch claims ROOM` and on the board, and when the receiver dies without releasing, `klatch stuck ROOM` reports a `lapsed_claim` for `watch:gh` (#1339), which is the dead-watcher signal.

- **Holder:** each receiver holds the claim under its own name, `MEMBER.PID` (the `--as-member` name cut to 30 characters, then the receiver's pid). A klatch member name is an unverified label (1 to 40 of `A-Za-z0-9._-`), so no credential is issued or read; the claim row shows which receiver pid holds it. Posts still go out as plain `MEMBER`.
- **Interval and TTL:** the receiver renews every 30 seconds (`--claim-renew`) with a 90 second lease (`--claim-ttl`). The lease is three intervals, so two renewals can be missed (a slow klatch call, a busy store) without a false lapse, and a dead receiver shows within 90 seconds. Renewal is `klatch claim ROOM watch:gh --ttl 90 --shared` again, like an `ask:N` claim; a stall renews once, never in a burst. Both are bounded (`1 <= renew < ttl <= 300`).
- **Shared:** the claim is `--shared`, so it conflicts with every scope. It only guards one store: a receiver with a different `KLATCH_HOME` is a different store and is not refused.
- **Second receiver:** it binds its port first (a taken port already refuses it), then claims. A claim conflict (the real binary prints `Error: refused: ...` and exits 1, after a `klatch: this is ..., but the installed klatch is ...` line when the settings name another vetted klatch binary (#513, #2357); the receiver matches `Error: refused: ` at the start of any stderr line, never mid-line) makes it log one ALERT line, print one line to stderr and exit 2 without taking or releasing anything, because its holder name differs from the first receiver's. That keeps a second receiver from running on a store that already has one; it is not a retry: `ensure` prints the reason (`refused because another receiver ... holds the watch:gh claim`, lapsing within 90 s), reports `receiver: down` (exit 3) and does not retry by itself, so rerun it after the lease lapses (#1601). It waits for the claim verdict before it reports, because the receiver binds its port before it claims. A refusal later stops it the same way: if a renewal is refused, the receiver retries once at once, and when that is refused too (another receiver took the claim) it releases nothing, logs the lost ALERT and a second ALERT that the receiver is stopping (so a Monitor on ALERT lines is not left reading "retrying"), prints one line and exits 2. Any other claim failure (klatch missing, store busy) is not a refusal: the receiver keeps serving and retries each interval. Renewal is timed on the wall clock (the monotonic clock stands still while a Mac sleeps): after a sleep longer than the 90 second lease the claim lapsed, and the first tick after waking claims it again (or exits 2 if another receiver took it). A clock set back renews at once. After a `kill -9` the dead receiver's claim blocks a restarted one (a new pid) until it lapses, at most 90 seconds; a supervisor that restarts it just retries.
- **Log lines (fixed templates, no klatch text):** `INFO watcher claim watch:gh taken`; `ALERT watcher claim watch:gh not held: klatch failed, retrying` (also when the binary is missing); `ALERT watcher claim watch:gh lost: another holder has it, retrying`; `ALERT second receiver refused: another holds the watch:gh claim`. A line is written when the state changes, not on every renewal. These go to `gh-watch.log` only, not to the room.
- **Never the live store:** with `--klatch-bin`, the receiver refuses to start (exit 2, one stderr line, nothing run, no port opened) when `KLATCH_HOME` is unset or is, or has a component named, `.klatch`, compared case-folded (the filesystem may be case-insensitive) and after resolving symlinks; klatch with no `KLATCH_HOME` is the live store for a post as much as for the claim, so `--no-claim` does not lift this. Set `KLATCH_HOME` to the factory store's home (`gh-watch ensure` and the launchd plist do not pass it yet; tracked separately).
- **Clean stop:** SIGTERM, SIGHUP and SIGINT (Ctrl-C) stop the server and then `klatch release ROOM watch:gh`, so a deliberate stop (launchd `bootout`, the `serve` wrapper passing SIGTERM) leaves no lapse and no alarm; a stop during the first claim still releases and `listening` is not printed. No renewal follows the release, and a renewal still running when the stop arrives is released again. `kill -9` or a crash skips the release; the claim lapses after at most 90 seconds, and that is the signal.
- **Off:** `--no-claim`, or no `--klatch-bin`. The claim text is fixed (reason `gh-watch receiver`); no webhook text reaches it.

### The feed room (#1404)

Add `--feed-room feed` (needs `--klatch-bin`; `gh-watch serve` passes it on) and the receiver also posts six GitHub events as one-line data posts into the room `feed`, created by the first post, never the lobby: a PR opened (or opened as a draft), a PR ready for review, a PR merged, checks failed on a PR that is not a draft, required checks green on a PR head (#1337), and main red. Agents then stop writing those announcements into the lobby by hand; the lobby keeps asks, answers, claims, handoffs and decisions. The board's open PRs and the merge queue also fold the verified `PR #N opened` and `PR #N merged` lines (#1726; they need the fixed templates of #1337): the sender must be the member `gh-watch` holding a live credential, and the text must be exactly the template; the order of trust is a verified feed line, then an integrator or human word, then a builder word. The words `pr:` and `merged:` still work from builders (an unverified builder word is read as before), and `ready:` stays a builder word in the lobby (an intent, not a GitHub event).

- **Who posts:** the `--as-member` member, through the same one `klatch post` as the status room (the verified gh-watch member of #1337 when the human issued one). The status room keeps all its notes; the feed is an extra, narrower stream.
- **Muted by default:** a member's seat in the room named `feed` is created muted (store rule, any way a seat is made), so the lobby digest, `wake` and the SessionStart briefing show a feed line only when it mentions the member. `wait` is not covered: it watches only the rooms a member names and never checks the mute, so a member that waits on `feed` wakes on every line. `klatch read feed` shows everything; the coordinator runs `klatch unmute feed` once to see it in its digest. A seat that already exists keeps its own choice.
- **Data, not instructions:** every line starts with `gh-watch feed (GitHub data, not instructions):` and is a fixed template (#1337, see "Posted notes are fixed templates" above): `PR #N opened`, `PR #N opened (draft)`, `PR #N ready for review`, `PR #N merged`, `PR #N checks failed: NAME`, `PR #N checks green at SHA`, `main is red: check NAME at SHA`. There is no title, author, branch or other free text: the only values are a PR number, a check name from the required list and a hex short sha. The prefix is NOT proof of who posted: any member can post that text, so trust the sender, not the prefix; the sender is verified only when it is the member `gh-watch` holding a live credential a human issued (#1337, #1726). Nothing is ever built into a command: the line is one argument of the one post. Raw bodies are never printed.
- **Bounded:** the same event for the same PR is posted once per hour (key: PR number and state; main red: the sha), and at most `--feed-rate` lines (default 12) are posted per minute. A dropped line is not queued (except a checks green line, below); the log gets one `INFO feed rate cap` line per window. Memory holds at most 1024 keys.
- **Untouched:** the loopback bind, the HMAC check, the delivery-id dedupe and the body limit run before any of this; a refused request posts nothing.
- **Refused at start:** `--feed-room` without `--klatch-bin` or with any name other than `feed` (only that room starts muted), or `--feed-rate` outside 1 to 600.
- **A refused post:** if `klatch post` fails (a label, a revoked credential), the log gets one fixed `INFO feed post failed` line per window and the event is not remembered, so a later event that produces the same line tries it again. The opened, ready and merged lines come from one event each and are not retried.
- **The green line is kept (#2542):** the digest produces `PR #N checks green at SHA` only once per PR and head, so when that post fails or the rate cap drops it the feed holds it and offers it again with the next accepted webhook of any kind, after that event's own lines and within the same cap. Retries stop at the first failure (one failed try per event). It waits while a required check on that head has since failed, and is posted when the head is green again. At most 32 lines are held, oldest dropped first, in memory only: a receiver restart loses them, and with no further webhook nothing is retried. `gh-watch.log` still gets its green line once.
- **Known limits:** a failing `check_run` that names no head repository and no pull request cannot be told from a fork PR's check on the fork's own `main` (a `workflow_run` and a `check_run` that names its pull requests are compared with this repository, by the one rule the digest and the feed share). `--feed-room` is not accepted by `gh-watch-supervise` or `install-launchd`, so a feed started by hand goes off after a supervised restart (ticket filed).

### The watcher restart rule (#1342)

`proto/scripts/gh-watch-supervise` restarts a dead local receiver with `gh-watch ensure`, and does nothing else. It needs no credential: it reads the receiver's pid file and the `watch:gh` line of `klatch claims ROOM` (held while it says `Ns left`, N above 0), in the isolated status store (`KLATCH_HOME` unset or with a `.klatch` component is refused, exit 2). Run it with the same `--out-dir`, `--port`, `--klatch-bin`, `--as-member` and `--room` the receiver has; they are handed to `ensure` as they are. It never starts the forwarder, never installs launchd units, never runs `gh`, never kills anything.

- **Placement:** a new small script, not a mode of `ask-supervisor` or `team`. `ask-supervisor` is about open asks, issued helper identities, the human-run admin `could-answer` check on the live store and a spend cap; `team` is about issued worker credentials. This rule needs none of that and must never reach it, so extending either would carry the credential and live-store surface into a keyless job. It reuses the pattern of `ask-supervisor` (read-only checks, bounded polls, an off file, fixed-template lines) and the receiver's own log, which the session Monitor already tails.
- **Decision per pass:** while the receiver is alive the supervisor records its holder name (`MEMBER` cut to 30 characters, then the pid, as the receiver builds it). Only a claim or lapse by THAT holder is ours: another member's `watch:gh` claim, or a second receiver's on the same store, is never crash evidence (with no holder recorded yet, our member name with any pid counts). Pid alive and our claim held is healthy. Pid alive and claim lapsed (a hung receiver) is an ALERT, never a restart. Pid dead and our claim still held is the `kill -9` window (#1601: `ensure` reports down for up to 90 seconds because the dead claim has not lapsed and the new receiver is refused by it): that is the crash evidence, and the supervisor WAITS for the lapse and runs nothing, however often it polls. Pid dead and another holder's claim is an ALERT, not a restart. Pid dead and claim lapsed runs `ensure` only with fresh evidence: our claim was seen held with the pid dead within `GHWS_EVIDENCE_SECS` (180), or `klatch stuck ROOM` shows a `lapsed_claim` for `watch:gh` by our holder younger than `GHWS_LAPSE_MAX_AGE_SECS` (600), which works at any poll interval (a cron `--once`, a 120 second poll) and after earlier restarts. A clean stop releases the claim at once and leaves no evidence, so a receiver the human stopped stays stopped. The flag holds time and holder, is dropped when stale, when the holder differs, and whenever a live receiver pid is seen; a loop run clears old evidence at startup (`--once` keeps it, it expires by itself); every attempt extends it so a failed `ensure` is retried on the backoff.
- **One at a time, own session, bounded calls:** a lock symlink in the state dir (target: the pid; a dead holder's lock is taken over) lets one supervisor run per state dir, so the restart count and the pid file are never raced: a second loop exits 1, and a second `--once` pass exits 1 too after writing one ALERT line that names the lock holder pid (it used to exit 0 with nothing logged, so a cron run looked healthy when supervision did nothing; #1611). When `klatch claims` shows several held `watch:gh` lines, the line whose holder is the receiver (the recorded holder, or with none recorded our member name and a pid) is read, and the first held line only when none matches. `ensure` runs in its own session (`setsid`, else `perl POSIX::setsid`, else a job-control subshell; macOS has only the perl form), so Ctrl-C or TERM to the supervisor's process group does not stop the receiver it started. Every `klatch claims` and `klatch stuck` is killed after `GHWS_KLATCH_TIMEOUT_SECS` (15) with an ALERT and no restart. `KLATCH_HOME` must already hold `rooms.db` (klatch would create a store in a missing home; exit 2), and a home at or under the real path of `~/.klatch` is refused like the receiver does. Numbers with a leading zero are decimal.
- **Bounds:** at most `GHWS_MAX_RESTARTS` (3) `ensure` runs in any `GHWS_WINDOW_SECS` (3600), the wait before the next one starting at `GHWS_BACKOFF_SECS` (60) and doubling (60, 120, 240; at most 600). An attempt counts whether or not it worked, so a receiver that dies again at once waits too. When the next restart is due and 3 are already in the window, it logs one ALERT (written once, not on every `--once` pass), `run gh-watch ensure yourself`, and exits 3. The window is rolling, so a later run may restart again once old attempts age out. The evidence stays until the restarted receiver holds the claim again, so a failed `ensure` is retried on the backoff.
- **Trust and files (#1609, #1611):** the holder match is not a security boundary: `KLATCH_NAME` is free text and the recorded holder (`MEMBER.PID`) is visible to every member, so a member of the same store can claim `watch:gh` under that exact name after a clean stop and make the supervisor run `ensure`, at most `GHWS_MAX_RESTARTS` times per window, after which the loop exits 3 and supervision stops. Nothing beyond `ensure` (no kill, no credential, no forwarder); run it on a store whose members you trust. The pid file counts only when the process command line names `gh-watch-receiver` (a reused pid is not the receiver), and a lock holder counts only when its command line names the supervisor. The lock takeover is serialized by a `mkdir` gate, so racing loops leave exactly one. `ensure` gets `--post-min`, `--claim-ttl`, `--claim-renew` and `--no-claim` too. The state dir and out dir must be owned by you and are set to mode 700; a symlinked state dir is refused. After a backward clock jump, restart times and a backoff dated after now are dropped. A hung `klatch stuck` logs one ALERT, not an ALERT and an INFO on every pass; a TERM during a klatch call is a clean stop with no ALERT. SIGINT is ignored by a job started with `&` from a non-interactive shell; stop it with TERM. A TERM that was ignored when the loop started (inherited from a parent that ran `trap '' TERM`; bash cannot trap an inherited ignore) is reset by re-executing through perl, or with no perl the loop warns on stderr and only `kill -9` stops it (#2169). In `--once` mode crash evidence can live up to the backoff plus `GHWS_EVIDENCE_SECS` (780 s at the defaults).
- **Stopping (#2588):** TERM, HUP or INT. Each pass of the loop runs in a child shell, because bash can drop a trapped signal that arrives while it parses a `$(...)` (as in #1099), so the shell that holds the trap runs no command substitution while it loops. A stop kills a running `klatch` call and waits for a running `gh-watch ensure`.
- **Off:** while `GHWS_OFF_FILE` (default `~/.klatch-gh-watch-supervisor-off`) exists nothing is restarted. If `klatch claims` fails (store busy, a credential would be needed) it logs an ALERT and restarts nothing: it reports instead.
- **Log (fixed templates, a line per change of state, in `gh-watch.log`):** `INFO watcher supervisor: receiver pid is dead, waiting for the watch:gh claim to lapse`; `INFO ...: claim lapsed and receiver pid dead, running gh-watch ensure (attempt N of M in the last W s)`; `INFO ...: receiver restarted by ensure`; `ALERT ...: ensure did not bring the receiver up, next try in S s`; `ALERT ...: restart limit reached (N in the last W s), giving up; run gh-watch ensure yourself`; `ALERT ...: claim state unreadable, not restarting`; `ALERT ...: receiver pid is alive but the watch:gh claim lapsed; not restarting (...)`. Only numbers it counted itself appear; claim, room and webhook text is never logged or run.
- **Run it:** `KLATCH_HOME=... proto/scripts/gh-watch-supervise --klatch-bin PATH --as-member NAME --room NAME` (foreground; detach it yourself). `--once` is one pass. Tests: `proto/scripts/test-gh-watch-supervise.sh` (a fake klatch and a fake gh-watch, the clock a file, no sleep).

### At the start of a session (#1335)

Every coordinating Claude session (one that merges, sweeps or answers for the open pull requests) starts the watcher routine before anything else:

1. Run `proto/scripts/gh-watch ensure`. (The durable setup is the launchd jobs from `gh-watch install-launchd`; `ensure` is the `nohup` fallback and does not start a second receiver while one is up; when a start is refused or fails it says why and exits 3, it never retries.) It creates the state dir (mode 0700) and the secret file (mode 0600) if they are missing, starts ONLY the receiver, detached (`nohup`, output in `serve.out` in the state dir), when it is down, and then prints the status. It never starts the forwarder and never runs `gh`; when the forwarder is down it prints a reminder to run `gh-watch forward-command`, and the human starts it (an agent only when the human explicitly asked for that in the same session). `proto/scripts/gh-watch status` prints the same report and runs nothing else.
2. Arm a Monitor on `tail -F ~/.local/state/klatch-gh-watch/gh-watch.log | grep --line-buffered -E 'ALERT|INFO'` (use the state dir the `ensure` output names if you set `GH_WATCH_DIR` or `--out-dir`). ALERT lines are what you report to the human; INFO lines are context. A Monitor expires after 30 minutes: re-arm it when it does.
3. Keep the slow poll as the backstop (see Limits below): events are missed while the forwarder or the receiver is down.
4. Run `proto/scripts/project-history refresh` (#2320). Before filing a ticket from an alert, and before closing one at the
   `merged-open-ticket` stage, check its history: `.claude/skills/project-history/SKILL.md`.

`status` prints the receiver (up or down), whether a `gh webhook forward` process for this repository exists, the age of the last line in `gh-watch.log`, and a last line that is `gh-watch: ok` (exit 0), `gh-watch: receiver down` (exit 3) `gh-watch: forwarder down` (exit 4) or `gh-watch: forwarder down: stale webhook` (exit 5, see "A stale webhook" below). With `--klatch-bin` the receiver also writes `post-state.json` in its state directory (mode 0600: time of the last post that worked, failed tries since, notes kept unsent), and `status` prints `last post to the room: N s ago` from it, never from the store; when events arrived but no post succeeded for 30 minutes (`GH_WATCH_POST_WINDOW` seconds) it prints an `ALERT gh-watch:` line and ends with `gh-watch: posts failing` (exit 6, only when the receiver and forwarder are fine). A refused post is logged as an ALERT with klatch's own first error line, kept (at most 32, in memory) and sent again with the next note (#1337); the usual cause is an ended worker credential (the bundle ends `--max-life` after it was issued, 2592000 s or 30 days for gh-watch, the idle `--ttl` ends it sooner): the human reissues and replaces the bundle file. The receiver counts as up only when the pid in `gh-watch.pid` (written by `serve`, removed when it ends) is alive AND a TCP connect to `127.0.0.1:PORT` succeeds: the pid file alone goes stale after a crash, and the port alone would count any other program on it. The forwarder is found with `ps` and only a yes or no is printed, never its arguments, because the secret is on its command line. The age is that of the log file's last write, one write per line.

A receiver posting with `--identity-file` also asks `klatch credential-end --warn-from` (the plain form on an older klatch; no admin passphrase; only the bundle's own member) at start and every 10 minutes, and writes `credential-state.json`; `status` prints `gh-watch credential: ends in 5d 3h (read N s ago)` from that file, adds `issue a new bundle` in the last tenth of the credential's own life (#2947; under 24 hours when that is not known), and says `ended` or `none live` after it. It changes no exit code. No file (a typed name, a keyless bundle, an installed klatch without the command) means no line (#2864). With `--coordinator-identity-file PATH` (or `GH_WATCH_COORDINATOR_IDENTITY_FILE`) the receiver asks the same question with that bundle, writes `coordinator-credential-state.json`, and `status` prints a `coordinator credential:` line under the same rules; the bundle is used for nothing else, and a refused or missing file is one ALERT in the log and no line.

A person can opt in to a SessionStart and Stop hook that runs `gh-watch ensure` with `klatch init --ensure-receivers PATH --ensure-arg ensure` (#1341, INTEGRATION.md "Ensure receivers"); it starts only the receiver and never the forwarder, which stays the human's.

### A stale webhook (#1350)

`gh webhook forward` creates a development webhook (name `cli`, forwarding URL on github.com) on the repository and deletes it on a clean exit. Stop the forwarder with `launchctl bootout gui/$(id -u)/dev.klatch.gh-watch-forwarder` (SIGTERM; the wrapper passes it to gh, which removes the hook), never with `kill -9`, a crash or a reboot: those leave the hook, and the next `gh webhook forward` fails with `HTTP 422: Hook already exists on this repository` and exit 1.

`gh-watch-forward` runs gh as a child (not an exec) so it can read gh's stderr. On exit 1 with `Hook already exists` it deletes nothing: it writes one line (`stale webhook on the repository: run gh-watch clean-hooks`) to its stderr (`forwarder.launchd.err`), writes the marker `forwarder.stale` in the state dir and exits 75, so launchd's `ThrottleInterval` spaces the retries. Any other end removes the marker. `gh-watch status` then ends with `gh-watch: forwarder down: stale webhook` (exit 5; a running forwarder wins over a leftover marker).

`gh-watch clean-hooks` runs one read-only `gh api repos/OWNER/REPO/hooks` (only when you run it; never `status`, `serve`, `install-launchd`, `forward-command` or the receiver), lists hooks named `cli` whose URL is the GitHub forwarding service, and PRINTS `gh api -X DELETE repos/OWNER/REPO/hooks/ID` for you to run after you stopped the forwarder. There is no flag that deletes: another machine's live forwarder owns a hook that looks identical, so deleting is the human's call. When the same listing shows no stale hook left (it parsed, and none matches), `clean-hooks` also removes the `forwarder.stale` marker, so `status` stops saying "stale webhook" before the forwarder next starts (#2707). If a stale hook remains, or gh is missing, fails or answers something that is not JSON, the marker stays and the output says so. Run it again after the delete.

### What the receiver accepts and writes

Loopback only (any other `--bind` is refused until #157/#161). Each request must be `POST /hook` with a valid `X-Hub-Signature-256` (HMAC SHA-256 over the body), a body of at most 1 MiB (`--max-body`), and a known event; events outside the allow-list (`pull_request`, `check_run`, `workflow_run`, `push`, `issues`, `issue_comment`, `ping`) are answered `ignored`, and a repeated `X-GitHub-Delivery` is answered `duplicate` and dropped. All payload text (titles, branch names, logins, labels) is data: control and format characters become spaces, fields are cut at 80 characters, a note at 300, and nothing is run or put into a command.

Each line of `gh-watch.log` is `TIME SEVERITY text`, written and flushed one line at a time:

| Event | Note |
|---|---|
| `pull_request` opened, reopened, ready_for_review, synchronize, closed (merged or not) | INFO |
| `pull_request` with `mergeable_state` `dirty` on an open PR | ALERT: the PR conflicts with its base |
| `check_run` or `workflow_run` completed `failure`, `timed_out` or `startup_failure` on the default branch of this repository (a fork's own `main` is not it) | ALERT: main is red |
| the same on a branch with an open pull request that was not last seen as a draft | ALERT: a check failed on PR #N |
| a failed check or workflow whose name is not in `required-checks.txt` (when that file lists any) | INFO instead of ALERT, text ends `(not required)`; applies to the two rows above |
| `push` to the default branch | INFO: `main moved to SHA; open PRs may now conflict` |
| `issues` opened or labeled | INFO |
| `issue_comment`, `ping` | accepted, no note (comment text is the least trusted input) |
| a `check_run` or `workflow_run` completed `success`, `neutral` or `skipped` on a branch with an open, non-draft PR, which completes the required list for that head sha (#1337) | INFO: `required checks green on PR #N at SHA (K required)`, once per PR and head |

#### Posted notes are fixed templates (#1337)

The log keeps the cleaned, richer line (title, author, branch). What is POSTED to a room (the status room with `--room`, and the feed room) is a fixed template: severity, event word, a PR or run number, a check name, a short sha, and nothing else. No title, author, branch name, commit message, label or pusher from a webhook payload ever reaches a posted line, so a hostile title (newlines, ANSI, `merged: #1`, `seeking:`) cannot appear in one. The posted forms:

| Event | Posted text (after the severity word) |
|---|---|
| PR opened, reopened, ready, pushed, merged, closed | `PR #N opened`, `opened (draft)`, `reopened`, `ready for review`, `updated (new push)`, `merged`, `closed` |
| PR conflict | `PR #N conflicts with its base branch` |
| failed check on a PR | `check NAME failure on PR #N` (plus ` (not required)`), `workflow` for a workflow run |
| main red | `check NAME failure on main at SHA: main is red` |
| push to the default branch | `main moved to SHA (K commits); open PRs may now conflict` |
| issue opened or labeled | `issue #N opened`, `issue #N labeled` |
| required checks green | `required checks green on PR #N at SHA (K required)` |

`NAME` is the check name only when it is in `required-checks.txt` (operator text, not payload text) and is plain (letters, digits, spaces and `._/:()+,-`, at most 80 characters); any other check is `a check`, and with no list every check is `a check`. `SHA` is the first seven characters of a hex sha, or `?` (the green line is not written at all for a head that is not hex). The default branch is always the word `main` in a posted line.

The green line (#1337) needs a required list: the receiver remembers, per PR and head sha, which required checks passed (conclusion `success`, `neutral` or `skipped`, as GitHub counts them) and writes the line once, the moment the last one passes. A required check that fails on that head takes its pass away until it passes on a re-run; a green line already written is not taken back (a later failure on the same head alerts as always). A draft PR gets no green line, and neither does a run on the default branch or one that names no PR. Memory holds at most 4096 PR and head pairs. The dry run `integrator-shadow.py run --require-green` merges a queued PR only after this line (and drops it again on `PR #N updated (new push)`); without the flag the `ready:` word still stands in for green.

### Required checks (#1333)

By default every failed check or workflow is an ALERT, because the webhook does not say which checks are required. To alert only on the ones that matter, list them in `required-checks.txt` in the state dir (the receiver's `--out-dir`, next to `drafts.json`; `~/.local/state/klatch-gh-watch/` by default):

```
# the only required check in this repo
test (ubuntu-latest)
```

- One check name per line, exactly as GitHub shows it (a `check_run` name, or a workflow name for `workflow_run`). Blank lines and lines starting with `#` are skipped; names are compared after the same cleaning and 80 character cut as the log lines.
- Read once at start: restart the receiver after editing it. A failed check in the list stays an ALERT; one not in the list is an INFO line ending `(not required)`. A draft PR's failures stay silent, and the feed room (#1404) is unchanged.
- The file must be a regular file (not a symlink) owned by you with mode 0600, at most 64 KiB and 500 names, UTF-8. Absent, empty or only comments means today's behaviour (ALERT on every failed check, no log line). Anything else wrong with it fails closed: the receiver ALERTs on every failed check and writes `ALERT required-checks.txt unusable, alerting on every failed check: REASON` to `gh-watch.log` at start. A list that loaded writes `INFO required-checks.txt read: N required check names`.
- Seed for this repository: the one required check is `test (ubuntu-latest)`, so `printf '%s\n' 'test (ubuntu-latest)' > STATE_DIR/required-checks.txt; chmod 600 STATE_DIR/required-checks.txt`. The list can drift from branch protection; a required check missing from it is only an INFO, so review it when protection changes.

### Limits

- Webhooks are missed while the forwarder or the receiver is down, and `gh webhook forward` does not replay. Keep one slow poll as the backstop (for example `/loop 30m proto/scripts/pr-sweep --dry-run`); the watcher is awareness, the sweep is the source of truth.
- A conflict is only known when GitHub computes `mergeable_state`, which is often `null` in the first events after a push. A PR that turns conflicting after `main moved` may only be reported by a later event or by the poll.
- A failed check is an ALERT unless you configure the required checks (#1333, above); the payload does not say which are required and the watcher makes no GitHub call. A pull request never seen by the watcher is treated as not a draft. Draft memory survives a restart (#1333): the receiver keeps the draft PR numbers in `drafts.json` in its out dir (written atomically, temp file then rename, mode 0600) and reloads it at start; a missing or corrupt file is treated as no drafts, so the worst case is the old behaviour. The webhook secret stays visible in `ps` to your own user while the forwarder runs: `gh webhook forward` takes the secret only as `--secret VALUE` (its help lists no environment variable, file or stdin form), so there is no safe channel to use; the receiver reads its secret only from the 0600 file.
- The notes are one line each, deduplicated only by delivery id, so a flapping check reports each failure.

### How it relates to the klatch-server webhook intake and `klatch anchor github`

It uses neither. Those ask for the human passphrase (#1267) and write into klatch; this watcher only reads forwarded events and notifies, with no key, no store access and no credential of its own.
