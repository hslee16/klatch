# Orchestrator.inc smoke run (a person runs it; #118, #126, #414)

One worker, one container, a real Claude Code, a spend cap. It settles items 1 to 5 of SPEC section 14.7
(`experiments/coordbench/SPEC.md`) and gives the facts the #126 recipe and the overlap table need. It is not a benchmark run
and measures nothing. Everything here is third party behaviour that this repository has not verified; where this file does not
know a name or a value it says "fill in" and does not guess.

Rules that hold throughout (owner decisions of 2026-11-26 on #118, #126, #414):

- Docker container (Linux), no host mounts except one output directory, egress limited to the model API.
- No GitHub: a bare local origin inside the container, no token.
- A scoped API key with a spend cap, never your own login. Do not paste the key into a file, a chat or a log; pass it by
  environment at container start.
- Nothing goes to the Orchestrator.inc project. Notes stay in klatch.
- Agents never issue credentials: you issue the bundles. Never put a bundle in a repository.

## Before the run (only you can do these)

1. Start Docker. Check `docker info` answers.
2. Make the key: an Anthropic API key made only for this run, in a separate workspace of the Anthropic Console with a monthly
   spend limit set on it (a key on an account with a small prepaid balance gives the same ceiling). Not your login and not your
   main key. The key's own spend cap is the spend cap of this run: the smoke run is manual, so the coordbench approval file
   (SPEC section 8) is not needed here; it is for the harness's paid benchmark runs later. The smoke run needs the key only
   for the model calls of one worker.
   Key source (owner, 2026-12-01): `ANTHROPIC_API_KEY` in Doppler project `governingdocs`, config `dev_alex`. Hand it to the
   container with Doppler, which keeps it out of every file, and with `--only-secrets` so no other secret of that config
   enters the container; `-e ANTHROPIC_API_KEY` (a name, no value) copies it from Doppler's environment to the container:

   ```
   doppler run --project governingdocs --config dev_alex --only-secrets ANTHROPIC_API_KEY -- \
     docker run --rm --init -e ANTHROPIC_API_KEY ... IMAGE
   ```

   This is a development key of another project, so it may have no spend limit of its own. Until you know it has one, treat
   the run as uncapped: one worker, a small task, watch usage in the Anthropic Console, and stop the container when the
   task is done. The factory forwards its whole environment, this key included, to every agent it starts, which is why the
   container is the isolation.
3. Issue the bundles, outside the repository, one per worker you allow (the smoke run uses one worker; a restart takes a new bundle, so
   issue several more than the workers you allow):

   ```
   klatch worker issue --count 2 --prefix ao --clearance internal --parent factory --ttl 3600 --out-dir POOL
   ```

   `POOL` is a directory under the output mount. Its files are the pool: one `*.bundle` each, mode 0600.
4. Build or fetch Orchestrator.inc at a commit you write down (the feasibility check of 2026-11-26 used d1222682). Its
   licence and its telemetry are unverified; read them from the repository, not from this file.

## Inside the container

Start the container with `--init`, a private HOME and AO data dir inside it, one published port for the AO daemon, and egress
limited to the model API. Fill in the exact egress rule for your Docker setup; the factory also contacts raw.githubusercontent.com
for a price table (no off switch, only a network block stops it, a warning not a failure) and downloads.claude.ai when a Claude
session is created (the update switches below stop that).

Set these before the daemon starts:

| Setting | Value |
|---|---|
| `AO_SENTRY_DSN` | empty |
| `AO_MANAGED_HARNESS_INSTALLS` | `off` |
| PostHog export off | `AO_TELEMETRY_REMOTE=off` (read from `docs/telemetry.md` at d1222682; the packaged app's own telemetry is not covered) |
| update and refresh switches (agent auto-update off) | all `off`: `AO_HARNESS_UPDATE_CHECKS`, `AO_VERSION_REFRESH`, `AO_TUI_VERSION_REFRESH`, `AO_UPDATE_WHILE_RUNNING`, `AO_UPDATE_WHEN_IDLE` (names and meaning read from `backend/internal/config/config.go` at d1222682; behaviour not verified) |
| `KLATCH_HOME`, `KLATCH_KEY_DIR` | a directory inside the container's private HOME, never `~/.klatch` |
| `CLAUDE_REAL` | absolute path of the real `claude` |
| `KLATCH_POOL_DIR`, `KLATCH_USED_DIR` | the pool from step 3 of the previous section, and an empty directory for taken bundles |

Then:

1. Install the wrapper as `claude` first on the daemon's PATH: copy `claude-wrapper.sh` to a directory named first in the PATH
   the daemon sees, name it `claude`, mode 0755. Check `claude --version` and `claude auth status` answer at once through it
   (a slow answer makes `ao spawn` fail with SERVICE_UNAVAILABLE).
2. Install klatch hooks at user scope in the private HOME, because `ao session kill` deletes the worktree and loses project
   scope installs: `klatch init --scope user --yes` (it only edits that HOME's `~/.claude/settings.json`; check which HOME
   you are in first). AO writes its own hooks into each worktree's `.claude/settings.local.json`; klatch merges beside them.
3. Create the bare local origin and a small fixture repository, register it as an AO project, start the orchestrator
   session, and spawn one worker with a small task (for example "add one function and its test, commit to main").
4. Let the worker finish or stop it at the cap. Stop the container.

## What to record (what I need back)

Put these in one text file in the output directory, with the raw logs beside it:

1. Versions: AO commit and whether it is a self-built dev copy or the packaged build; `claude --version`; the klatch binary
   sha256 (`shasum -a 256`); the Docker image and the CPU architecture (`uname -m`).
2. Did klatch hooks fire under real Claude Code launched by AO? Evidence: the lobby or the worker's room has the
   SessionStart line, the member shows as verified, and the SessionEnd hook revoked the bundle (the used bundle's token stops
   working).
3. Did `klatch --discover` find the session through AO's process tree (run it as the worker, or read what the hooks logged)?
4. Did real `claude` accept AO's flags (`--session-id`, `--permission-mode auto`, an inline `--settings` JSON,
   `--append-system-prompt-file`)? Paste the argv AO used and any refusal.
5. Did any TUI first-run screen (trust, theme, login) block the worker? Say which, and what you did to get past it. Each one
   is a human intervention and a finding.
6. Did the daemon's own hooks and klatch's coexist under a real agent (both fired, neither overwrote the other)?
7. Egress: every host the container contacted, from the Docker network log or the egress rule's counters.
8. What the worker did: its commits on the bare origin, whether it claimed paths, posted, handed off.
9. What did not work, in your words, even when it seems small.

Things this run cannot settle and records as not verified: packaged-build telemetry (needs the Electron app, outside this
design), x86_64 (unless your machine is), the GitHub observer and CI routing (need the separate throwaway account), and cost
(no stream, so unknown until a measurement path exists).

## The wrapper

`claude-wrapper.sh` (#1935) takes the next unused bundle from the pool by an atomic rename for every launch of an agent, names it
for the factory's `AO_SESSION_ID` and the launch number (`fixture-1.1.bundle`, then `fixture-1.2.bundle` after a restart),
exports `KLATCH_IDENTITY_FILE` as the path of the taken bundle (never its contents), and runs `CLAUDE_REAL` with the arguments
unchanged. A restart takes a NEW bundle because the smoke run of 2026-12-01 found the earlier one revoked after the agent exited
(most likely the SessionEnd hook), so the pool must hold more bundles than workers: one per launch, restarts included. Earlier
bundles stay in the used directory and are never reused; `launches.log` there lists session, launch number, the bundle's name in
the pool and the time (no contents). The agent does not get the pool, the used directory, the key directory or `CLAUDE_REAL` in its
environment (the factory forwards its whole environment to every agent); `KLATCH_HOME` stays. The wrapper answers `--version`
and `auth` without touching the pool. It refuses an unsafe session id (exit 2), an empty pool (exit 3) and a bad configuration
(exit 4). Its tests are `test_wrapper.py` (a fake claude and a fixture pool, no model, no key, no network; they pass under macOS
sh and under dash on Debian). It does not revoke a bundle; the SessionEnd hook does, and it creates no credential.

## The reaper

`reaper.py` (#1936) is the launcher script of SPEC 14.2: it polls `ao session ls --json`, treats a worker session as finished when
it is terminated or has stayed `exited` past a grace period (an agent that restarts shows `exited` for a moment), writes a marker file
for it named by klatch's rule, and runs `klatch anchor reap --dir DIR` so the claims anchored `ao:<session id>` are released. Every poll
appends one JSON line (time, worker count, live count, items finished, any error) to its log for the driver. Run it inside the run's
container, outside any coding-agent session:

```
python3 -I reaper.py --root RUN_ROOT --ao /path/to/ao --klatch /path/to/klatch --done-dir RUN_ROOT/done --log RUN_ROOT/reaper.log --private-home
```

`anchor reap` needs the admin passphrase at a terminal, and #1267 keeps unattended acts on a person's own store human-run, so the
reaper acts only on the run's own store: it sets a random passphrase for that store through the bench's pseudo-terminal seam, keeps it
in memory, never writes or prints it, and refuses to start when the store, the key directory or its own files are outside the run
root, when the store is `~/.klatch` (use `--private-home` only inside the run's container, where HOME is the run's own), or when
`KLATCH_IDENTITY_FILE` is set. klatch itself refuses to set the first passphrase from inside a coding-agent session; then the reaper
drops itself, says so in its log, and claims wait for their lease while the worker counts keep flowing.

Tests: `test_reaper.py` (a fake `ao` and a fake `klatch` that insists on a real terminal; no model, key or network) and the
real-binary check `real-reaper-check.sh /path/to/linux/klatch`, which runs the same flow against a real klatch in a container.
Verified once with klatch 0.2.0-alpha.1 on aarch64 Linux: a terminated session's claim was released and a working session's kept.
Not yet run against a real Orchestrator.inc.
