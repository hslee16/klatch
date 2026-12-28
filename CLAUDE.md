# Working in this repository

Short list of the rules an agent follows here. Each links to the document that holds the detail.

## At the start of a session

If you coordinate (merge, sweep, report on open pull requests), run `proto/scripts/gh-watch status`: the durable way to keep the
receiver and forwarder up is launchd (`proto/scripts/gh-watch install-launchd` prints the plists and commands for the human to
run; an agent never installs them). When the receiver is down and nothing is installed, `proto/scripts/gh-watch ensure` is the
`nohup` fallback. Then arm a Monitor on
`tail -F <state dir>/gh-watch.log | grep --line-buffered -E 'ALERT|INFO'` and re-arm it when it expires (30 minutes). ALERT
lines are what you report (with `<state dir>/required-checks.txt` present, a failed check not listed in it is INFO; PR-SWEEP.md,
"Required checks"). Keep the slow poll as the backstop. `ensure` starts only the receiver. Only the human starts the
forwarder (`gh webhook forward`), or an agent when the human explicitly asked for it in that session. Stop the forwarder with
`launchctl bootout gui/$(id -u)/dev.klatch.gh-watch-forwarder` (SIGTERM, the clean exit that removes its webhook), never
`kill -9`: a killed forwarder leaves a stale webhook and the next one fails (`gh-watch status` exit 5, then the human runs
`gh-watch clean-hooks`, which prints the delete command and deletes nothing, #1350). Detail:
[proto/scripts/PR-SWEEP.md](proto/scripts/PR-SWEEP.md), "At the start of a session".

If you coordinate, also run `proto/scripts/coordinator-check` (after each wake too): one read-only print of the lobby board, open
asks, claims, stale claims, stuck cases and the gh-watch status line; it never posts, claims, merges or starts anything.
Detail: [DOGFOOD.md](DOGFOOD.md), section 5.

Every session that will work on tickets also runs `proto/scripts/project-history refresh` once, so history searches see what
is new (see "Tickets"; if it cannot run, carry on with the fallback in the skill).

## Waiting

Never write an `until grep` or `sleep` loop to wait on an event or a file (14 duplicate loops were left behind by one builder
on 2026-11-22). For a long command start it once with `run_in_background`, post `parked:` and end the turn; one wait per long
command. To wait on a room use `klatch wait ROOM --only PREFIX --timeout S`; to wait on a pull request block on one event, `gh event listen --resource PR_URL --event com.github.pull_request.check_suite.status.changed.v1 --timeout S`, then read the state once (#3112). Background tasks and Monitors end with the
session. Detail: [INTEGRATION.md](INTEGRATION.md), "How an agent learns of events without a shell loop".

## Heavy commands

Run cargo builds, clippy, tests, the gate and the cheap checks through `proto/scripts/build-slot COMMAND...`, so one heavy
command runs at a time on the machine. Detail: [CONTRIBUTING.md](CONTRIBUTING.md), "One heavy command at a time".

## Tickets

Use the `project-history` skill (`proto/scripts/project-history`) at each of these points; it searches issue and pull request
history and checks the claims against the code:

- Before filing a GitHub issue. The body ends with `History checked:` (the queries and the related numbers).
- Before starting work on a ticket: `proto/scripts/ticket-start N` (runs `brief N` and `inflight N`, one line when both are empty), then look for later decisions that supersede it.
- Before closing, re-scoping or calling a ticket a duplicate. Link the evidence.
- Before changing behaviour that looks wrong: it may have been decided on purpose.

Detail:
[.claude/skills/project-history/SKILL.md](.claude/skills/project-history/SKILL.md).

## Merging

Branch and open a pull request; never push to `main`. Merge only after the checks on the PR head are green,
with `proto/scripts/merge-if-green PR`. Never force-push.
Never rebase: merge `main` into the branch instead. Sources: [CONTRIBUTING.md](CONTRIBUTING.md) ("Working on klatch"),
[proto/scripts/PR-SWEEP.md](proto/scripts/PR-SWEEP.md) ("What it never does"),
[proto/scripts/INTEGRATOR.md](proto/scripts/INTEGRATOR.md).

## Writing

No em dashes in anything you author (code comments, docs, fragments, commit messages). See
[changelog.d/README.md](changelog.d/README.md) and [design/items/README.md](design/items/README.md).

## Credentials

Agents never issue credentials, and never touch a live key store or `~/.klatch`; a person runs `klatch worker issue` and
`proto/scripts/team` (issuing refuses inside a coding-agent session by design). See [CONTRIBUTING.md](CONTRIBUTING.md)
("Running a team of headless workers") and [SECURITY.md](SECURITY.md).
