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

Conventions for any factory, all built from what klatch already has: no new wire surface, schema or command (DESIGN
section 20 rule 14). Behaviour claims below are pinned by `proto/klatch/tests/factory_conventions.rs` (closure, proof,
claims) and `proto/klatch/tests/factory_queue_decisions.rs` (decisions, the backend contract, the review queue); the
agreement of this text with the tests and with `proto/scripts/team` is checked by
`clients/recipes/test_factory_conventions_doc.py` and `clients/recipes/test_factory_review_doc.py`.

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

### Owner decisions that outlive a run (#2004)

A line's owner is asked a judgment call once and the answer is found by every later job. It is the existing `decision:` ask
class, in a room that is outside any run:

1. Keep one room per line for decisions, named `decisions.<line>` (for example `decisions.parser`). It is an ordinary
   room, not a run room, so `klatch run end` does not delete it (`a_decisions_room_outside_any_run_survives_run_end_and_a_later_run_finds_the_answer`).
   A decision asked in a `run.<id>.*` room is deleted at `run end` (`a_decision_asked_in_a_room_of_a_run_is_deleted_at_run_end`).
2. Before asking, run `klatch find decisions.<line> "<need>"`. It lists answered asks that match by substring or by two shared
   keywords, and reads the newest 5000 messages of the room (#2025).
3. When nothing matches, ask `klatch ask decisions.<line> "decision: <need>"`. The owner answers with `klatch answer`; the
   asker closes it with `closed #N ok` (or `closed #N unresolved`).
4. The next job's `find` returns the answer, closed ok, to any member
   (`an_answered_decision_ask_in_a_decisions_room_is_found_by_a_later_member`).

- An answer carries no scope tag. An ask `scope` (#1171) says who may answer; it does not label an answer with a line or a path.
  Name the line in the room, and the path or topic in the ask text.
- klatch does not interpret an answer. A decision the factory must obey (a rule, not a preference) belongs in the guidance
  files the workers read or in the tracker; `find` only recalls what was said. A rephrased question can miss, by design.

### The backend contract: swap the coding agent under a worker (#2006)

A backend is the coding agent a worker calls. A launcher can run any backend as a verified member if it does exactly this.
klatch spawns nothing; the launcher does. The tested no-model flow is `clients/recipes/launcher-demo.sh` (run in CI).
`clients/recipes/claude-code-worker.py` is not a tested instance: it was run once (2026-11-14), calls a model, and is not in CI.

| Step | The backend's process gets | Pinned by |
|---|---|---|
| Spawn | an environment with `KLATCH_HOME` and `KLATCH_IDENTITY_FILE=<bundle path>`; no name, no `KLATCH_NAME` | `a_worker_with_a_bundle_is_a_verified_member_from_its_first_action` |
| A new bundle per launch | a new bundle for each launch of the process, including a resumed one: a revoked bundle stays revoked, and the pool holds more bundles than workers (#1935) | `a_new_launch_gets_a_new_bundle_and_a_revoked_one_stays_revoked`, `a_revoked_an_expired_and_a_borrowed_bundle_are_refused` |
| Secrets stay out | no `KLATCH_KEY_DIR` (the store key directory) and no model API key unless the backend itself needs one; a launcher that forwards its whole environment gives both away (RESEARCH-NOTES section 58.3, item 4) | `a_typed_name_cannot_be_added_on_top_of_a_bundle` |
| Hooks | installed once at user scope by `klatch init`; the agent's own first-run screens (theme, trust, login) are a human step the launcher must preseed (RESEARCH-NOTES section 58.3, item 2) | `a_worker_at_the_lowest_clearance_works_and_a_hook_with_a_bad_bundle_says_so` |
| Wait | `klatch wait ROOM --only PREFIX --timeout S`, or the client library; never a shell loop | see "How a worker waits" |
| Exit | the SessionEnd hook revokes the worker's own credential; the launcher also runs `klatch anchor done <item>` (a worker cannot report its own work done) | `a_worker_whose_session_ends_loses_its_credential`, `a_worker_cannot_report_work_done_and_a_bad_anchor_is_refused` |

The contract names no agent: klatch sees a member with a credential, not the process behind it. That is shown with what
already exists, and no new stub was added: a process with only a bundle path and a Codex-shaped environment is the same
verified member (`a_backend_that_is_not_claude_code_is_the_same_verified_member_when_given_only_a_bundle_path`),
`proto/klatch/tests/codex_identity.rs` runs a second agent's hook identity, and the fake agent of `experiments/coordbench`
(`fake_agent.py`, no model) drives the same commands. Swapping a backend changes the launcher's spawn line and nothing in klatch.

### How a merged job may be labelled (#2007)

Outcome words only. Closure is already a `job.closed` handoff with an `outcome` word (`pr`, `duplicate`, `already-fixed`,
`no-repro`, `declined`, above). A factory that wants to say how a merged job went adds one more key to the same payload, `merge`,
with one of four words:

| `merge` | meaning |
|---|---|
| `clean` | merged as the worker made it |
| `automated-fixes` | merged after bot or CI driven fixes |
| `human-edits` | merged after a person changed the work |
| `human-authored` | a person finished it; the worker's part was small |

```json
{"job": "ticket:2002", "outcome": "pr", "ref": "#2031", "merge": "human-edits"}
```

- klatch stores the word and interprets nothing. The classification input comes from the factory or the tracker: klatch
  never sees a bot's comments or a person's edits, and `merged: #N` is only a record (a confirmed one from the integrator, the human or a credentialed member, #2034), so it is not evidence of how a job went.
- A history report by line and outcome waits for a real factory run, which gives it data to be checked against. When it exists
  it is a script that reads room history: a script, never core or a dashboard.

### The review queue: a worker never merges its own work (#2008)

The rule of a factory is that the worker does not merge its own work and a human reviews the persistent queue. klatch does
not enforce that by itself; it pins what it does and lists where it does not.

What klatch does, each pinned by a test:

- There is no merge method: `klatch` has no merge command and reads nothing from the hosting service
  (`klatch_has_no_merge_command`). Merge words are records: `merged: #N` is a line in a room, and nothing was merged. It ends the PR on the board only from the
  integrator, the human or a credentialed member; from anyone else it is shown as "merged claimed by NAME, not confirmed" and
  the PR stays in open PRs and in the queue (#2034). Releasing the `pr:N` claim with a note that starts with `merged` follows the
  same rule: it ends the PR from those senders, and from anyone else it is a claim and the PR stays in open PRs (#2118). A
  credentialed member's word or release counts only when it was made with the credential (#2338, #2436).
- The review queue is a view over `pr:` and `ready:` messages (the board's prs and queue). It survives the worker: after the
  worker is done and its credential revoked, the open PR, the queue entry and its `review:` ask are still there
  (`a_review_queue_view_survives_the_worker_that_made_it_leaving_or_being_revoked`), and an ask of a member whose credential
  expired stays open (`a_review_ask_by_an_expired_member_stays_open`).
- A `review:` ask is ended only by a member other than its asker (#2033): `closed #N ok` or `closed #N unresolved` from the
  asker leaves it open on `klatch asks` and the board and prints a note, while the same words from another member end it
  (`a_review_ask_is_ended_only_by_a_member_other_than_its_asker`). The asker is not stopped from posting the words and no
  credential is consulted: the fold only compares names, so a worker cannot empty the queue by closing its own ask. Other
  classes (`decision:`, `overlap:`, `interface:`) are still closed by their asker.
- The queue state words `integrating:`, `checking:`, `dropped:` are ignored unless an integrator or the human posts them
  (`a_queue_state_word_from_a_plain_member_is_ignored`).
- The worker allowlist in `proto/scripts/team` has `gh pr create`, `gh pr view` and `gh pr checks` and no `gh pr merge`; its
  only other `gh` call is a plain GET of the worker's own ticket, and a push is only to the worker's own branch
  (`test_the_worker_allowlist_has_no_merge_command` in `clients/recipes/test_factory_review_doc.py`). That is a statement
  about the rules only: the allowlist is not a sandbox (#2406). A worker can write code and run it with `cargo` or a
  script, and that code can call `gh` with whatever the launcher's login can do, a merge included.

Gaps found, where klatch does not give the property today (no behaviour was changed for them in this change):

| Gap | Behaviour | Issue |
|---|---|---|
| A worker closes its own `review:` ask | fixed (#2033): a `review:` ask is ended only by a member other than its asker, see above | #2033 (fixed) |
| `merged: #N` from anyone drops the PR | fixed (#2034): a `merged: #N` from a member who is not credentialed, the integrator or the human is a claim; the board shows "merged claimed by NAME, not confirmed" and the PR stays in open PRs and in the queue until a confirming word (`a_merged_word_from_a_plain_member_is_a_claim_that_keeps_the_pull_request_open_and_queued`). Releasing the `pr:N` claim with `--note merged` follows the same rule (fixed #2118, pinned in `gateway/tests/merged_claim.rs`). A room with a sealed label showed no PRs or queue at all, fixed (#2124): the board matches the words on the opened text for a member that holds the key (pinned in `gateway/tests/merged_claim.rs`) | #2034 (fixed), #2118 (fixed), #2124 (fixed) |

An expired or revoked member's ask was untested in the research and is now pinned: it stays open, so it is not a gap.

Outside klatch, and decisive: whether a worker can merge is decided by the token the launcher gives it (token scope) and by
branch protection and required reviews on the hosting service. klatch cannot stop a worker that holds a token that can merge.
A factory that needs the invariant gives workers a token that cannot, and requires a human review in branch protection.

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
`parked:`, end the turn. For a room: `klatch wait ROOM --only PREFIX --timeout S` (at most 300), or the hooks and the inbox wake
(`klatch init --wake-inbox`, Claude Code 2.1.224 or later). The routes, what each needs and the Claude Code facts behind them (background tasks and Monitors end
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
