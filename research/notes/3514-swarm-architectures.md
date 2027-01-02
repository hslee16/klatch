Letta's swarm architecture study against klatch (2027-01-01, ticket #3514)

Source: Letta, "Studying Swarm Architectures" (2026-12-29), <https://www.letta.com/blog/studying-swarm-architectures/>,
read in a browser on 2027-01-01. Every figure below from that post is **reported by its authors**. Nothing of theirs was run
or reproduced here. The klatch side was checked against the repository on 2027-01-01.

### What the post reports

Three ways to organise a lead agent and its workers, each with one open-source harness, on two long tasks (speeding up
vLLM decoding, 6 hours with 8 GPUs; FrontierMemory, 60 minutes), with three models and three runs per cell.

- **Message Board** (SwarmChat): persistent agents post to channels, threads and DMs, any agent to any agent.
- **Metaharness** (DeepSeek Harness SuperAgent): an orchestrator dispatches isolated workers and relays their reports.
- **Dynamic Workflows** (Letta Code): the orchestrator writes a script; state passes through program variables.

| Model | Decoding speedup, Board / Metaharness / Workflows | FrontierMemory pass rate, same order |
|---|---|---|
| Claude Opus 5.5 | 42.3 / 12.6 / 32.8 % | 62.2 / 42.2 / 60.0 % |
| GPT-6.3 Astra | 41.7 / 19.9 / 35.0 % | 55.6 / 26.7 / 31.1 % |
| Gemini 4 Neon | 21.4 / 4.8 / 20.4 % | 57.8 / 20.0 / 66.7 % |

They report that Message Board was often much more expensive on the long task, that for Message Board and Metaharness
there is no central view of cost, and that the board's lead came from workers sharing failed attempts and catching each
other's bugs as they worked.

What the setup does not show:

- Three runs per cell, with wide spread within cells.
- Each architecture is a different harness, so more than the way agents communicate changes between arms.
- The peer communication explanation rests on examples from traces; no arm turns peer messages off in one harness.
- In the one traced decoding run, Dynamic Workflows reached 48.2% for 596 USD against Message Board's 49.8% for 1,456 USD.
- The authors ran their own harness as one arm, on a benchmark of theirs for one of the two tasks.

### Where klatch stands against the three

klatch is a substrate, not a harness: it launches no model and schedules no work. Its rooms are the Message Board shape.

| In the post | In klatch | Difference |
|---|---|---|
| Channels and DMs between any agents | rooms, `klatch dm` | same shape |
| Threads | none: an answer is tied to its ask by text (#234, no reply-to, PROTOCOL.md) | decided on purpose |
| Posting findings and failures | `post`, `fact` (what was seen and how it was checked, #3057), the team block in rooms with a goal (#3056) | whether agents do it is not measured |
| Avoiding duplicate work | `claim` with a lease, `goal` and `part`, `goal-check`, `wait-part` | klatch has more than the post describes |
| A message reaching a busy or idle agent | hooks, wake, channel | still a known gap (#2769) |
| An orchestrator | a coordinator member; `proto/scripts/team` launches headless workers (repository only) | klatch has no orchestrator of its own |
| Isolated workers whose reports are relayed | subagents that never join a room | klatch is not in that path |
| Workflow scripts | belongs to the harness; workflow agents may join a room | klatch adds no workflow engine (#3062: not a scheduler) |
| Cost per run | `stats` gives counts and hook time, no tokens from member harnesses | the post's cost point applies |
| Replay of a run | `history` and `stream` give messages only; claims and releases are not readable by a member (#3521) | gap |

### Against our own results

Nothing of ours tests what the post tests, and nothing of ours shows that a team beats one agent.

- M0, Haiku, short tasks, N = 10 per arm (section 74; B0 is git only, K1 and K2 are two klatch arms): on the chain scenario, as recorded, completion was 8 of 9 for git
  only, 5 of 7 for K1 and 9 of 9 for K2; median wall time 163, 132 and 134 s; median cost 0.71, 0.81 and 0.77 USD. The
  primary completion tests were not significant.
- Local model, split-work and recovery fixtures (`experiments/coordbench/COST-RULE-3060-L.md`): a solo agent and a
  git-only team both passed 8 of 8, and the team took about 7 to 8 times the wall time.
- A private local team-versus-solo experiment with one model found solo faster everywhere and no task that only the team
  solved (comments on #3064 and #3052).
- INTEGRATION.md section 14 already says to start with one agent.

The difference in setting matters: their tasks run for an hour to six hours, are parallel, and one agent does not finish
the job to a ceiling; their models are frontier models. Ours run for minutes, and on most of them a lone agent already
passes, so pass rate cannot move. They report that the weaker model gained far less from a swarm (+4.5 against +19.9
points); we have no result that tests this.

The cost of chatter is real on both sides: they report higher cost for the board, and our bench counts more tool calls for
teams than for one agent. Each klatch wake can also cost a model turn that reads the whole context again (#3399).

### Recommendation

- **Adopt: nothing yet.** klatch already has the communication shape that did best. The post is no reason to change
  behaviour or model-read text.
- **Test, when a paid or long local run is approved (#3060):** the comparison the post did not isolate. Same harness,
  same model, same budget: workers that message each other through a room, against the same workers whose messages can
  only go to the lead. It needs a long, parallel task that one agent does not finish within its budget; without that it
  will repeat what we already have.
- **Drop:** an orchestrator, a workflow engine or isolated-worker dispatch inside klatch.
- **Open for the owner:** whether klatch should show token or cost figures that a harness reports (today it stores none
  from members), and whether members may read claim history (#3521).

The figures item of #3514 is covered by the research note on figure tools and by `design/figures/` (#3519, #3520).
