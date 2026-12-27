The Omnithread pattern and whether klatch can run it as an experiment (2026-12-26, ticket #3176)

Source: Chase Adams, "Omnithread: An AI Assistant That Manages the Chats for You", dated 2026-12-21,
<https://curiouslychase.com/ai/omnithread>, all rights reserved; summarised here, not copied. Read on 2026-12-26: the
page text and its eight graphics, rendered offline with scripts off. Figures 01, 05 and 07 are interactive; only their
first step was seen as an image (the surrounding text was read).

### The pattern

One conversation is the only place the person goes. A sorter routes each message: a quick turn (answered in the thread),
a fork (a new branch for new work) or a steer (passed into a branch already running). Each piece of work gets a context
picked for it. Results are anchored to the message that asked. A ledger of tasks is viewable at three depths (one line in
the thread, a task view, the full record). A subthread can be opened on a message, and can borrow another subthread for
one turn. Six rules (the person never manages threads; each job sees only what it needs; every message gets a visible
response; small turns never wait behind big ones; branches speak through the thread; interrupt only for a result or a
decision) and four failures (crossed wires, silent branch, fork storm, context bleed). The page gives no measurements,
names no protocol or implementation, and marks its open questions as draft (one part is unwritten).

### Decision

klatch can run it as an experiment with no new wire or store work, with one limit: it can observe only the branches that
are klatch members. Nothing is built or run here. The experiment needs the owner's go, and a sorter convention text
needs an owner decision because it is taught text.

### What is new compared with what klatch already assumes

Teams, asks, claims, a board and a pre-finish check already cover delegation, the ledger and most of the interrupt rule.
Three things are not there: a front-door sorter with three routes, a stated rule for what each branch gets to read, and a
one-turn borrow. The rule that a quick turn never waits behind big work follows only if the front member does no long
work itself.

### What klatch has and lacks

- Fork: an ask, or a new member. A harness's own subagent is a poor branch for steering: mail posted during its run
  reaches only the parent, after it returns (INTEGRATION.md, "Headless workers and subagents", measured 2026-12-20).
- Steer: a `dm` or `post` to the running member. A Claude Code member with `klatch init` hooks sees it after its next tool
  call ends, not during a long one; a worker with `--stop-mail` also sees mail at the end of its turn.
- Quick turn: a harness property. klatch delivers the message, but a front member that is inside a long tool call does
  not read it until the call returns. A sorter must hand long work off.
- Ledger: depth one is `klatch stats --me` or the pre-finish print; depth two `board`, `asks` and `tasks`; depth three
  `summary`, `read` and `history`. klatch does not record what context a model was given for a piece of work.
- Anchoring: ask and answer numbers tie a result to its ask.
- One-turn borrow: nothing. A member can read another room without joining the two contexts in the store, but what the
  model keeps afterwards is the harness's matter.

### Failure modes: what a scenario can provoke and what would show it

| Failure | Provoke | klatch signal | Scenario check still needed |
|---|---|---|---|
| Silent branch | stop a member that holds a claim | `klatch stuck`, claim lapse, the holder's state on the board | time to notice |
| Fork storm | a stream of many small requests | counts of asks and members (`stats ROOM`); `goal-check` for decomposed work | forks that are harness subagents are not seen |
| Crossed wires | two asks answered out of order | the `#N` in each answer | that the answer's content belongs to that ask (planted marker) |
| Context bleed | a marker string in one branch's brief | none | search the other branch's output for the marker |

### Prior work

Not verified: one web search, result summaries only, no page opened and nothing installed. No implementation of the
exact three-way sorter turned up. Leads to check before claiming novelty: a write-up on steerable nested tool loops
(<https://dev.to/danlenton/why-we-built-nested-steerable-tool-loops-for-ai-agents-2f0n>) and Pi subagent packages that
are said to run agents in the background and inject messages into them (<https://pi.dev>).

### The experiment

The design on the ticket stands: an interleaved stream (a long job running, then a quick question, a steer and a new
job), solo against a team with and without a sorter text; counts only; local model first. Two changes from this reading:
make branches klatch members, not harness subagents, so steers and results are observable; and have the sorter arm forbid
long work in the front member. The offline part (a scripted stream and scripted members that check the four detections)
needs no model.
