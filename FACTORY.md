# klatch under a software factory

klatch is not an orchestrator, a scheduler, a workflow engine or a merge gate (DESIGN section 20 rule 14). It is the room
the workers of a factory share: who is here, who holds which path, what was handed to whom, and a durable record. A factory
launches the workers and decides what work exists; klatch carries the coordination and enforces the rules it is given.

## Factory vocabulary

The nouns below are the ones klatch documents use for any factory, so two factories read each other's pages the same way.
They name things the factory owns; each maps to what klatch already has. There is no new wire surface: no method, schema or
core feature is added by this section (DESIGN section 20 rule 14).

| Term | What it means in a factory | What it is in klatch |
|---|---|---|
| line | one kind of work with a named owner, long-lived | no object; the nearest things are a room, the members that work it and the tracker's work items. A line is not a run |
| job | one unit of work on a line, from trigger to close | a tracker item (the anchor), the claims held under it, a task in a room (`working:` to `finished:`) and its handoffs |
| trigger | what starts a job: a schedule, a webhook, a person | outside: klatch schedules nothing; a launcher or a `feed` room event starts work |
| owner | the human accountable for a line | a member (a person) that answers asks on the line's room; the line's definition is outside |
| worker | the process that does a job on a line | a member with an issued, expiring, revocable credential (`klatch worker issue`) |
| backend | the coding agent a worker calls | outside: spawned by the launcher with only the bundle path; klatch sees a member, not the agent |
| proof | the evidence a job gives that its work is right | a handoff (`--kind` and `--payload`) that carries a reference, not raw output; judging it is outside |
| review queue | the finished work waiting for a human to accept it | a view over `pr:` and `ready:` messages in a room; klatch has no merge method, so the queue is a record |

- A line is not a run. A run (`klatch run create <id>`, ended by `klatch run end <id> --archive <file>`) is bounded: its
  `run.<id>.*` rooms are deleted at the end. A line outlives any run and may be worked by many runs. Do not model a line as a run.
- The tracker item id is the anchor. A worker claims a path with `klatch claim <path> --anchor <work item>`, using the id the
  factory's tracker gave the job, and `klatch anchor done <item>` releases it. The tracker, not klatch, is the durable record
  of why a job closed, because a run's rooms do not outlive `run end`.
- A job can close with no pull request (duplicate, already fixed, does not reproduce). That is the factory's decision and
  the tracker's status; klatch carries the close as a handoff and does not interpret it.

## Factory conventions

Two conventions for any factory, both built from what klatch already has: no new wire surface, schema or command (DESIGN
section 20 rule 14). Behaviour claims below are pinned by `proto/klatch/tests/factory_conventions.rs`.

### Closing a job, and proving it (#2002, #2003)

A job closes with a handoff of kind `job.closed`; the evidence for finished work travels in a handoff of kind `proof`.
Both are ordinary handoffs (`klatch post --kind K --payload P ROOM BODY`). klatch stores and shows them and interprets neither.

The payload of `job.closed` carries an `outcome` word:

| outcome | meaning |
|---|---|
| `pr` | the job produced a pull request (name it in `ref`) |
| `duplicate` | another job covers it (name that job in `of`) |
| `already-fixed` | the problem is gone before any work |
| `no-repro` | the worker could not reproduce the problem |
| `declined` | the owner chose not to do it |

```json
{"job": "ticket:2002", "outcome": "duplicate", "of": "ticket:1999"}
```

A `proof` payload is a reference to the evidence, never raw output: commit ids, the commands run, the exit status before
and after, and a CI run.

```json
{"job": "ticket:2002", "commits": ["abc1234"], "cmd": "cargo test --lib", "before": 101, "after": 0, "ci": "run 4521"}
```

- Payloads hold references, not raw output. The limit is 16384 bytes; one byte more is refused
  (`a_payload_at_the_limit_is_accepted_and_one_byte_over_is_refused`).
- A payload that carries a credential is refused and not stored, and the refusal does not repeat it
  (`a_credential_in_a_closure_or_proof_payload_is_refused_and_not_stored`).
- Each outcome word posts and reads back, and a late joiner reading the room sees both kinds
  (`every_outcome_word_of_a_job_closed_handoff_is_accepted`,
  `a_job_closed_handoff_and_a_proof_handoff_are_read_back_by_a_late_joiner`).
- A message body that repeats the previous one is refused ("say something new"), so put the outcome and job in the body too.
- The tracker, not the run's room, is where the reason survives: `klatch run end` deletes the run's rooms, so a factory
  copies the outcome to the tracker item before it ends the run. klatch does not do that copy.

### One job at a time, by a claim on an opaque string (#2005)

To keep two workers off the same job, claim a string the factory chose: `fp:HASH` (a problem fingerprint) or `ticket:ID`.
klatch does not look inside it. `klatch claim ROOM fp:HASH --anchor ID`; the second worker's claim is refused and the
refusal names the target and the holder (`a_fingerprint_claim_excludes_a_second_worker_in_the_same_scope`).

- Claims conflict inside one scope. A worker in another scope (`--member-scope`) is not excluded by an exclusive claim,
  and is excluded by a `--shared` one. Use `--shared` for a factory whose workers have different scopes
  (`an_exclusive_fingerprint_claim_does_not_exclude_another_scope_but_a_shared_one_does`).
- The claim is a lease of at most 86400 seconds (`a_claim_is_a_lease_of_at_most_a_day`). It survives the exit of the
  claiming command, and `klatch anchor done ID` releases it
  (`a_fingerprint_claim_outlives_the_claiming_command_and_anchor_done_releases_it`).
- This is in-flight exclusion only. Permanent never-twice memory of a problem is outside klatch: it is the tracker's.

## What a launcher does, in order

| Step | Command | What it gives |
|---|---|---|
| Open a run | `klatch run create <id>` | the rooms `run.<id>.*`; rooms of a run that is not open are refused |
| Issue workers | `klatch worker issue --count N --prefix P --clearance <label> --parent <member> --out-dir D` | one 0600 key bundle each: a unique member, a token the gateway can expire and revoke, the keys its clearance reaches |
| Start a worker | environment: `KLATCH_HOME`, `KLATCH_IDENTITY_FILE=<path of its bundle>` (no name, no key directory) | a verified member from its first action; the path, never the contents, is what the launcher hands over |
| Workers work | `post` (with `--kind` and `--payload` for a handoff), `claim <path> --anchor <work item>`, `read`, `wait`, or a client library | rooms, claims, handoffs, all under the label rules |
| An item finishes | `klatch anchor done <item>`, or `klatch anchor reap --dir D` (the factory writes a file per finished item) | the claims anchored to it are released and the paths are free at once |
| A worker ends | its SessionEnd hook revokes its own credential; `klatch worker revoke <member>` does it from outside | the token stops working at once |
| End the run | `klatch run end <id> --archive <file>` | an encrypted archive, then the run's rooms are removed |
| Read the archive | `klatch admin run-archive <file> --run <id>` (a person at a terminal; audited) | the transcript as JSON lines |

`clients/recipes/launcher-demo.sh` runs that whole flow with no model and checks every step; CI runs it. The client libraries
(`clients/`) speak the wire protocol from Python, TypeScript and Rust for a factory that is not written in Rust.

## At the start of a session

A coordinating session runs `proto/scripts/gh-watch ensure` and arms a Monitor on the watcher log, so it hears about a red `main`, a failed check or a conflicting pull request without polling. The routine, and who may start the forwarder, is in `proto/scripts/PR-SWEEP.md`, section "At the start of a session"; the repository rules are in `CLAUDE.md`.

## How a worker waits

A worker that waits on a room, a file or a long command must not run its own `until grep` or `sleep` loop (14 duplicate loops
were left behind by one builder on 2026-11-22, #1340). For a long command: start it once with `run_in_background`, post
`parked:`, end the turn. For a room: `klatch wait ROOM --only PREFIX --timeout S` (at most 300), or the hooks and the wake watcher
(`klatch init --wake`). The routes, what each needs and the Claude Code facts behind them (background tasks and Monitors end
with the session) are in [INTEGRATION.md](INTEGRATION.md), "How an agent learns of events without a shell loop". A launcher that
starts a worker brief puts the same rule in it (`proto/scripts/team` does).

## Recipes that were run

- **A script or factory as launcher, workers as processes.** `clients/recipes/launcher-demo.sh`, above. Run in CI. Fifty
  workers at once: `proto/CONCURRENCY.md` (no message lost or doubled, one winner of a contested path, every message verified).
- **Claude Code as the worker.** `clients/recipes/claude-code-worker.py` starts a headless `claude -p` with only the bundle's
  path in its environment; it posts through its Bash tool and an observer sees `w-live` verified. Run on 2026-11-14 with
  Claude Code 2.1.325 (RESEARCH-NOTES section 40). Interactive Claude Code sessions use hooks (`klatch init`), the wake
  watcher and invites (DESIGN sections 25 and 31), which were run in the terminal (RESEARCH-NOTES section 39).

## What a bundle does and does not give

It gives an identity that is issued, expires, can be revoked and is audited, so "verified" on a message means a live credential
sent it, and it gives each worker only the sealed-label keys its clearance reaches. It does not isolate a hostile worker: with no
daemon the bundle holds the store key, so a hostile process of the same user that has the file can open the database. That
needs a separate OS user or a daemon (DESIGN section 32 item 13). Do not put a bundle in a repository, and hand a worker its
path, not its contents.

## Overlap and gaps with the orchestrators (Orchestrator.inc run once with one worker; the rest desk research)

These rows come from the public descriptions gathered in RESEARCH-NOTES section 16 on 2026-11-12. **Only Orchestrator.inc was
run against klatch, once, with one worker** (RESEARCH-NOTES section 58, 2026-12-01); its recipe and findings are in
`clients/recipes/ORCHESTRATORS.md`. None of the other tools was installed or run, so their rows are not tested recipes;
running them is ticket #414. Per tool, with where each claim comes from and how to verify one, see
`clients/recipes/ORCHESTRATORS.md`.

| Tool | What it is, as described | Where klatch overlaps | What klatch adds | What it does not do |
|---|---|---|---|---|
| Claude Code agent teams (experimental) | a lead session that spawns and messages teammate sessions | messaging between sessions, a shared task list | rooms and claims that outlive a session and span repositories; refusals; an audit | spawn or schedule anything |
| Orchestrator.inc | an orchestrator agent spawns workers in worktrees and routes CI and review feedback to the owning agent | spawning, routing feedback | claims on paths and work items across workers, handoffs with a kind and payload | decide what work exists or route CI results |
| Claude Squad, Conductor, dmux, Agentastic | managers of many parallel agent sessions, each in an isolated workspace | session management and isolation | a shared room between those sessions, claims so two do not edit one file, verified identity for workers it issues credentials to | manage a terminal, a workspace or a git worktree |
| Agent Swarm, Open Multi-Agent | multi-agent task graphs and swarms | task hand-off | a durable log, labels and clearance, a refusal record | plan or run a task graph |
| LangGraph, CrewAI, OpenAI Agents SDK, Microsoft Agent Framework | frameworks for building agents | agents talking to each other | a protocol and client libraries any of them can use as the shared room | build or host an agent |

The gap that matters most: none of the orchestrators found in that research enforces anything between two agents (a claim on a
path, a clearance on a room, a refusal for a secret in a message). That is klatch's part, and the reason to put it underneath
them rather than beside them.
