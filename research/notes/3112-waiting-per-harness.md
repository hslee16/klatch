How an agent waits for an event in each harness: the table behind "never poll in a loop" (desk research from the two harness notes and DESIGN, 2026-12-19, ticket #3112)
Question (owner, 2026-12-18): the PR rules now say to block on one event with a timeout, not poll `pr-ledger` every 3 minutes. What is the equivalent for Pi, Codex and Hermes? Method: read the two existing harness notes (#3049 Hermes, #3076 Pi and omp) and the Codex decisions in DESIGN.md (items 59 and 108); no new live session was run for this note, so every cell says whether it was measured.

### The rule in one line
Block on one event command with a timeout, then read the state once. Two commands do it from any shell: `gh event listen --resource PR_URL --event ... --timeout S` for a pull request, `klatch wait ROOM --only PREFIX --timeout S` for a room. They need a harness that can run a shell command and wait for it, which all four below can.

### The table
| Harness | Wait for a pull request or a room | Mail arriving while idle | Source and status |
| --- | --- | --- | --- |
| Claude Code | `Monitor` on the command, or `run_in_background` then end the turn | Channel or hook | In use; the rule text is written for it |
| Pi, omp | The shell tool runs the command with its timeout; the klatch extension can also steer a message in | `agent_settled` then `sendMessage` with `followUp` and `triggerTurn` (omp: `sendUserMessage`), guarded by dedupe and a cap | Desk research and a live check against a fake model server (#3076); the wait command itself was not run inside Pi |
| Hermes | The terminal tool runs the command with its timeout; no background monitor was found | Not needed for mail before a turn: `pre_llm_call` hooks are pushed (works with `{"context": digest}`, `klatch hook --format context` is #3116); an idle Hermes has no wake | Measured for the hook shape (#3049); the blocking command not measured |
| Codex | The shell tool runs the command with its timeout | Synchronous hooks only (SessionStart, UserPromptSubmit, PostToolUse); Codex skips async hooks, so the wake hook is never installed; `klatch doctor` probes `codex queue --help` for a queue path (DESIGN items 59, 108) | From DESIGN and the changelog; no live Codex run for this note |

### What follows for the rules
- The rule needs no per-harness wording beyond "one event command with a timeout, a Monitor where the harness has one". A harness without a monitor blocks in its shell tool for at most the timeout, which stays under its tool timeout (choose the timeout below it).
- What differs is only how mail reaches an idle agent, and that is the wake path (healthy default per harness, #2324), not the waiting rule.
- Open and unmeasured: whether each shell tool allows a block of a few minutes (the tool timeout of Pi, Hermes and Codex), and whether a long block starves the steer path in Pi. A cheap check per harness is one `klatch wait lobby --timeout 120` inside a real session; that is the next step if the owner wants the cells above measured.
