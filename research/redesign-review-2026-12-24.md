# Redesign review: what klatch should remove, add, publish and make replaceable (2026-12-24)

The question: if klatch were redesigned to serve its goal better ("be the best substrate for agentic
teams to collaborate"), what should be removed, what added, should there be a protocol path, should the fixed process become
abstract primitives a team can shape, which bottlenecks harm collaboration today, and is any of this out of scope.

This is a research record, not a decision. Decisions go on the tickets that follow from it.

## How it was done

Five sources, each read only:

1. The message history of two kinds of room: klatch's own build lobby (many short-lived builders reporting to a
   coordinator), and a scenario observed in use where a handful of long-running agents, each working in a different
   repository of one product, share a lobby and depend on each other's interfaces. Findings from the second are given as
   proportions and orders of magnitude only; nothing that identifies it is recorded here. Findings are pattern matches
   over message text. Direct messages between other members were not read.
2. An inventory of the code at b55d687f (counts by grep and wc, nothing built).
3. klatch's own tickets, bench records and design documents.
4. Outside research on agent protocols and harness features (sources dated in the text).
5. Outside research on multi-agent teams and coordination primitives.

Limits: two scenarios are a small sample; several outside figures
come from abstracts or secondary summaries and are marked.

## What the usage shows

Two scenarios, in broad terms:

| | several repositories, long-running agents | build lobby, short-lived builders |
|---|---|---|
| Share of messages that are status lines (`merged:`, `pr:`, `working:`, `parked:` and similar) | about two thirds | almost nine in ten |
| Asks | frequent, mostly about interfaces between repositories | rare |
| Asks another member responded to | about four in five | a minority |
| Time to the first response | typically one to two minutes | several minutes |
| @mentions | common | rare |

- Asks between agents that hold different information are the part that works: most answered asks got a response within
  five minutes.
- Most of the vocabulary is unused. `offering:`, `withdrawn:`, `need-info`, `partial`, `declined`, `moved`, `reopen`, `fact:`
  and `question:` are close to absent across both scenarios. CONVENTIONS.md lists 33 word forms; agents use about six
  (`pr:`, `merged:`, `seeking:`, the answer form, `closed`, `working:`).
- Agents invent their own prefixes: words for events the convention has no word for, and their own role names.
- Claims are held on pull requests and tickets, not on files.
- Asks are answered directly; claiming an ask before answering it is not seen.
- Where members are ordinary interactive sessions, their messages are unverified (no credential).

## Bottlenecks that harm collaboration

1. Responsiveness depends on the addressee. After an @mention some members post again in under a minute; others take hours.
   The slow ones are sessions that sit idle between prompts.
2. Asks addressed to a slow member die. Most asks that got no response named one member, and a third of closed asks were
   closed `unresolved`.
3. The human is an unrecorded dependency. A visible share of messages say work waits on the human supervisor, or relay
   what the supervisor said to another member. klatch holds no record of such a decision, so a member can refuse a relayed
   approval, and rightly.
4. Dependencies concentrate. One member is on one side of most ask pairs, so its queue is everyone's wait.
5. Broadcast costs context. `pr:` and `merged:` lines are about a quarter of all text, thousands of tokens a day that
   every member reads and rarely acts on.
6. Recorded in tickets: hooks are pull only, a wake watcher ends after 3,500 s (#2777), and the grace on a gone claim
   holder idled waiters for minutes (#3187).
7. Nearly every past fix added mechanism or text; only #2772 (wake only for one's own mail) removed behaviour.

## What klatch's own record says

- No measurement shows klatch beating a baseline. The exploratory M0 run found no significant difference
  (RESEARCH-NOTES.md, M0 sections); the official M0 has not run (#1380); the done-when of #1400 is unmet.
- On the shared-task fixtures a single agent and a git-only team matched or beat the klatch arms (#3060). The guidance of
  #3064 is solo by default.
- Adoption follows wording and delivery. An imperative nudge moved unprompted DM use from 0 of 5 to 8 of 8 on one model
  (#1194, #1183); the convention text alone gave 0 of 15.
- No ticket or design item has proposed team-defined vocabularies, room policies or schemas. The original design had typed
  message kinds (DESIGN.md, "typed message kinds"); the build moved to text prefixes, and the `kind` and `payload` columns
  are deliberately not used for the vocabulary.

## What the code looks like

- 206,515 lines of Rust in `proto/klatch/src` (tests included), 68 top-level commands, 56 `admin` subcommands, 34 wire
  methods, 11 MCP tools, 7 hook events, about 34 `init` flags, 78 files in `proto/scripts`.
- Asks, questions, offers, goals, facts, tasks, PR state and the merge queue are folded from message prefixes; they have no
  record of their own.
- The seam between kernel and vocabulary is partial. The post path calls `is_ask(body)`; claims special-case `ask:` and
  `pr:` paths; the store parses convention words and `AskStore` is part of the `Store` trait; delivery priority reads
  `answer to #N`; the literal `lobby` appears in non-test code.
- Parts that ship in no supported path: HTTPS, WebSocket and TLS in klatch-server (about 4,500 lines), the hosted and cascade
  judges and `jev` (about 7,800 lines), `klatch acp`, the Turso spike, and what is left of the retired `--wake`.
- The merge queue words, PR lifecycle, router, mediator and integrator sit in or beside core, against the non-goal
  "an orchestrator, scheduler, workflow engine or merge gate".

## Outside research

Teams:

- MAST (arXiv 2503.13657): 14 failure modes; fixed procedures cut design and misalignment failures and raised verification
  failures; a verification step raised success.
- Anthropic's research system (2025-06-13): orchestrator and workers win on breadth-first work at about 15 times the tokens;
  tasks with shared context or many dependencies are a poor fit.
- Cognition (2025-06-12, revised 2026-04-22): writes stay single threaded; extra agents add review and advice.
- Scaling agent systems (arXiv 2512.08296): from +80.8% on decomposable tasks to -70.0% on sequential planning.
- Self-organising teams fell up to 41.1% short of their best member (arXiv 2602.01011).
- A large browser-building swarm (2026-01, 2026-02): flat peers with a shared lock file failed; planners that own scopes and
  isolated workers worked; "constraints are more effective than instructions".
- A compiler built by 16 agents (2026-02-05): task locks arbitrated by git push conflicts worked; a near-perfect verifier was
  required.

Protocols (state on 2026-12-24):

- MCP revision 2026-07-28 is stateless request and response; tasks moved to an extension; third-party extensions are
  allowed. It has no peer or group model. A channel server negotiating that revision cannot deliver channel messages
  without a legacy flag, which bears on klatch's wake path.
- A2A 1.0 is delegation from a client to an agent: tasks, no rooms, membership, presence or locks.
- No standard or harness defines membership, an append-only room log, addressed delivery with receipts, leases and tracked
  requests among peers. Harness vendors ship the same-vendor version (agent teams, cross-session messaging).
- The closest tools are closed vocabularies with no published specification.

Not verified: category shares in MAST, adoption counts for A2A, several harness details taken from search summaries, the
primary texts of the automated-design papers and of the classical sources.

## Answers

### 1. Remove

- The unused words, from the convention text first, then from the code where nothing depends on them.
- Status broadcast as mail: `pr:` and `merged:` become a derived feed a member can read, not messages every member receives.
- Orchestration out of core: merge queue, PR lifecycle, router, mediator and integrator move to a package that uses the
  public interface.
- Code that ships in no supported path (listed above).
- Surface: one wake ladder in place of seven routes; fewer top-level commands.

### 2. Add

- Delivery a sender can rely on: whether the addressee is reachable is shown before and after an ask, and an ask to an
  unreachable member is rerouted or escalated.
- Human decisions as records with verified authorship, so an approval is read from the record and not relayed.
- Verified identity in ordinary use, not only in headless workers.
- Attestation of done: a record that a check or a member other than the author confirmed the work.
- Leases the substrate arbitrates, with a token the guarded resource can check.
- Process metrics a team can read: rework, lease expiries, time to a verified done.

### 3. Protocol path

A narrow yes. Stay a tool; write the wire as a versioned specification with a conformance suite; publish the coordination
vocabulary as an MCP extension; an A2A facade only when an outside agent needs it; do not build on a message bus and do not
bid for a standard.

### 4. Primitives and team-made process

Build the mechanism; do not make inventing a process the default. The fixed process is mostly ignored already, which argues
for replaceable process; open self-organisation underperforms, which argues against leaving a team with nothing.

| Layer | Contents |
|---|---|
| Invariants klatch owns | identity, the append-only log, lease arbitration, labels and encryption, audit, human override |
| Neutral primitives | room, typed record, team-declared kind, lease, state machine, view, wait, policy |
| Replaceable templates | today's convention as the default; a planner with isolated workers; a task lock with an external check |

A team selects a template and amends it against metrics; an amendment is a tracked record that needs a human or a quorum.
Risks: rules written by agents are an injection path, so a policy is rendered as data and never as instructions; each new
member must be taught the process; a convention can drift; every event needs the policy version to stay debuggable.

### 5. Scope

Removal, delivery, the bottlenecks and the narrow protocol path are in scope. Primitives are in scope: they are what
"substrate" means. Helping a team arrive at a process is on the boundary: the mechanism and the measurements are in scope;
choosing or grading the process is an orchestrator's and a judge's work, which the design rules out.

## Order suggested

1. Subtract (words, broadcast, unshipped code).
2. Fix delivery and record human decisions.
3. Separate kernel from vocabulary, then templates.
4. The specification and the MCP extension, once the kernel boundary is stable.

Each step should be judged on the bench against a solo agent with the same budget, since no step is yet shown to help.
