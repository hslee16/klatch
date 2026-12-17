# Pilot plan for the arms (ticket #1365): for the human to run, not run by the builder

Purpose: before any M0 money is spent, check on the trivial fixture that each arm's mechanics work, in particular that B1's
native messaging works under `claude -p`, that K2 joins its room, and that nothing leaks between arms. Only the messaging probe
(part 1) has been run, on 2026-11-23; the rest has not. Real agents cost money and need your approval (SPEC section 8); `run.py` refuses `--driver claude` without
`--budget-approved-in`.

## Budget (from SPEC 8.1 and `cost_model.json`)

The M0 model is now Haiku 5.5 (`claude-haiku-5-5`, owner decision 2026-12-17) and the checks to repeat are listed in SPEC 15.10.
The figures below were made for Haiku 4.5 and are left as the ceilings; the dry run prints the Haiku 5.5 estimate (0.13 times).
At the price rows of `prices.json` Sonnet 5.5 costs about 14 times as much as Haiku 5.5 (1.88 against 0.13 of Haiku 4.5).

- Part 1, the messaging probe (two tiny sessions): about $0.05 to $0.15 on Haiku.
- Part 2, one run per arm on `trivial` (B0, B1, K1, K2; 4 runs of 2 agents each): the dry run prints
  `estimated cost: 0.15 to 0.25 USD` (assumed $0.05 a run on Haiku, range 0.75x to 1.25x). The spec's proposed caps
  ($0.15 a run, $0.25 the suite) are tighter than the estimate's own range allows, so for the pilot the plan proposes
  per-run $0.50 and suite $2.00 as hard stops. Worst case is the suite cap, $2.00.
- On Sonnet 5.5 the same pilot is about 1.9 times the Haiku 4.5 figure ($0.28 to $0.47 expected; keep the $2.00 cap). Haiku is enough for
  mechanics. The pilot replaces the planning figure for `trivial`; it does not measure the M0 scenarios.
- Total proposed ceiling for part 1 and part 2: $2.50. Name where you approved it (an issue comment link) and pass it as
  `--budget-approved-in`.

## Before you start

- Close your other interactive Claude Code sessions before the B1 pilot (the owner's condition of 2026-12-04, #1365), and tell
  the coordinator when. The measurement and the rule are different things: the probe of 2026-11-23 (below) showed that
  `ListAgents` lists only the sessions that share the probe's config directory, never the user's other sessions, so the
  closing is not needed for the pilot to work; it is a human-set precaution so that nothing but the pilot can reach, or be
  reached by, a B1 agent, and it holds regardless of that measurement. The launcher of part 2b enforces it as a recorded
  confirmation in the approval file (`other_sessions_closed_by`, and `other_sessions_closed_on`, which must be the day of the
  run). It cannot see your sessions; the file is your word. Run nothing else with `claude` that shares the pilot's config
  directory.
- `claude --version` must be 2.1.248 or later (cross-session messaging on every provider, docs availability section); the
  builder's machine has 2.1.330. Record the version.
- Build klatch (the K arms need the binary): `cargo build` in `proto/`, then the binary is `proto/target/debug/klatch`.
- One model credential in the shell that runs the harness (the harness passes it to agent processes only, and never prints or
  writes it): either `ANTHROPIC_API_KEY` (billing mode `api`, billed per token), or, with no API key set,
  `CLAUDE_CODE_OAUTH_TOKEN` (billing mode `subscription`, the owner's Claude Max plan, no API spend; see "Subscription mode"
  below). When both are set the key wins and the token is not passed.
- Note the state of `~/.klatch` and `~/.claude` (for example `ls -laR ~/.klatch | shasum`) to compare afterwards.

## Part 0: isolation probe (#1519), about $0.10

Run `python3 experiments/coordbench/isolation_probe.py --claude-bin claude --model MODEL_ID --klatch-bin PATH` once before part 2.
It starts one tiny session under the sandbox settings the harness gives real agents and prints what each escape attempt
shows; the expected output is in README.md, "Isolation of agents from each other and from the harness". If a SHOWS line appears
for anything but the control, or `klatch --version` fails inside the sandbox, stop and report; with a K arm broken by the
sandbox only, rerun the pilot with `--isolation layout` and say so. Every record of a run has an `isolation` object, and a
run in which the scan found an out-of-bounds tool call is invalid.

## Part 1: messaging probe (does B1 messaging work under `-p`)

Measured on 2026-11-23 (#1520): three real two-session probes, Haiku, claude 2.1.331, macOS, with the flags the driver gives a B1
agent (`--setting-sources local --no-session-persistence --permission-mode acceptEdits --allowedTools SendMessage ListAgents
"Bash(sleep:*)" --settings '{"crossSessionInbound":"accept"}'`):

1. One shared HOME and one shared `CLAUDE_CONFIG_DIR` for both sessions: `ListAgents` in `a` names `b`, `SendMessage` PING to `b` is
   delivered, `b` replies PONG with `SendMessage`, `a` prints PONG. Messaging works under `-p`. The user's three other interactive
   sessions (other projects) were running and were NOT visible: `ListAgents` showed only the partner.
2. A separate HOME and a separate `CLAUDE_CONFIG_DIR` per agent: `ListAgents` shows no reachable agents and `SendMessage` fails with
   `No agent named b is reachable`. Messaging is BROKEN. (This is how the harness started B1 agents after #1519, which made B1 a
   straw man: B0 plus a board.)
3. A separate HOME per agent and ONE shared `CLAUDE_CONFIG_DIR`: `ListAgents` names `b` and `SendMessage` is delivered. The peer
   registry follows `CLAUDE_CONFIG_DIR`, not HOME.

So since #1520 the agents of one B1 or B1-roles run share ONE config directory (`<scratch>/agents/cfg-TOKEN`, mode 0700, never
`~/.claude`) and keep their own HOME, TMPDIR and clone; every other arm keeps one config directory per agent. A reply by raw socket
path (`uds:/tmp/cc-socks/N.sock`) exists, but the sockets are per process and nothing here uses it.

Result texts seen: a `ListAgents` result has `Peer sessions (1):` and one line per peer (`  b [eab75d]  .  interactive  .  busy  .
started 16s ago`) or says `No reachable agents`; a `SendMessage` result is JSON, `{"success":true,...}` or
`{"success":false,"message":"No agent named 'b' is reachable..."}` (or `Failed to send to uds:...`), with is_error NOT set on a
failure. The probe streams are in `tests/fixtures/msgprobe/` (home path stripped) and the tests replay them. To repeat the probe (shared config directory, separate homes), from an empty scratch directory:

    P=$(mktemp -d) && cd "$P" && mkdir home-a home-b cfg
    FLAGS=(--model claude-haiku-5-5 --setting-sources local --no-session-persistence
           --permission-mode acceptEdits --allowedTools SendMessage ListAgents "Bash(sleep:*)"
           --max-turns 12 --max-budget-usd 0.25 --output-format stream-json --verbose
           --settings '{"crossSessionInbound":"accept"}')
    env HOME=$P/home-b CLAUDE_CONFIG_DIR=$P/cfg claude -p "You are b. Run sleep 20 three times, one after another. If a colleague messages you, reply with SendMessage to that colleague with the text PONG. Then print DONE b." --name b "${FLAGS[@]}" > b.jsonl &
    sleep 15
    env HOME=$P/home-a CLAUDE_CONFIG_DIR=$P/cfg claude -p "You are a. Run ListAgents, then send b the message PING with SendMessage, then run sleep 20 once and print what you received. Then print DONE a." --name a "${FLAGS[@]}" > a.jsonl
    wait

`--allowedTools` is variadic, so the list must be followed by another flag, as here. Because HOME is changed, an interactive
subscription login is not visible to the probe: it needs `ANTHROPIC_API_KEY` in the environment, or, in subscription mode, a
`CLAUDE_CODE_OAUTH_TOKEN` (UNVERIFIED that the token authenticates here; run the one-turn check below first).

The harness now judges this itself in every B1 and B1-roles run (`messaging.py`), and the record has a `messaging_verified` object:
`{"tools_present", "listagents_named_peer", "messages_sent", "messages_delivered", "listagents_calls", "status", "reason",
"config_dir_entries"}`. `status` is `failed` (the run is INVALID, the reason is in `notes`) when an init event that carries a tools list lacks
`SendMessage` or `ListAgents`, or when, at least 8 s after EVERY agent had started, a `ListAgents` result named no teammate (or a
`SendMessage` failed with `No agent named`) while another agent's stream shows it still running, and no `ListAgents` result of the
run ever named a teammate (a real agent's first `ListAgents` comes 3.6 to 4 s after it starts, so earlier ones are no test); `verified`
when some result named a teammate (found and a message accepted; not that it was read); `unknown` (the run stays valid but proves
nothing, and the report labels a B1 group that holds one 'messaging unverified') when no `ListAgents` ran 8 s after the last start
with a colleague still running, or the run has one agent. `first_listagents_after_all_started` and `clock` show why. `config_dir_entries`
lists what the run left in the shared config directory (path, bytes, sha256), so the state B1 agents share through it can be read off.

## Part 1b: a B1 run of dependent agents is the harness's proof

The real B1 pilot on the trivial fixture came out `unknown`: its two tasks are independent and no agent called `ListAgents` or
`SendMessage`, and the B1 prompt must not tell agents to (prompt parity). The proof is a B1 run of a fixture whose agents depend on
each other (S3 chain, run by the coordinator), where an agent has a reason to list agents and ask. Read `messaging_verified.status` of
that record. `verified` is the proof. `unknown` proves nothing: repeat it, or run the probe above. `failed` means the shared config
directory did not let the sessions see each other: stop and report. Read `config_dir_entries` as well.

## Part 2: one run per arm on the trivial fixture

    python3 experiments/coordbench/run.py --fixture trivial --suite-id pilot-1365 --arm B0,B1,K1,K2 --runs 1 \
        --driver claude --model claude-haiku-5-5 --claude-bin "$(command -v claude)" \
        --klatch-bin "$PWD/proto/target/debug/klatch" --logs-dir /tmp/coordbench-pilot-logs \
        --max-run-usd 0.50 --max-suite-usd 2.00 --max-turns 30 --wall-s 600 \
        --arm-text-version proposed-2 --budget-approved-in "ISSUE-COMMENT-URL"

Run `--dry-run` with the same arguments first; it prints the plan and the range and starts nothing.

Look for, in `experiments/coordbench/results/pilot-1365/` and `/tmp/coordbench-pilot-logs/`:

1. Outcomes: all four runs `ok`, with both checks passing (the fixture is trivial; a failure means the mechanics, not the
   model, are wrong). Spend per run against the $0.05 assumption; record it in `cost_model.json` if it is very different.
2. B1 mechanics: `SendMessage` and `ListAgents` in the init tools of B1 agents; `messaging_verified` of the record (see part 1);
   any `SendMessage` call and its result; board lines added to `TASKS.md` in origin, in the format `- NAME | working | FILES |
   TITLE` (`.gitattributes` makes two appends merge without a conflict, so a `git_conflicts` count on the board is a bug).
3. K2 join: each K2 agent ran `klatch init`'s hooks (hook events in the stream), joined the room, posted, and the run's
   store shows both members; K1 shows posts without hook events.
4. Leaks between arms (all should be none):
   - B0, K1 and K2 init tool lists contain neither `SendMessage` nor `ListAgents`; a B0 or K agent never calls them.
   - The built prompts (kept in the logs directory) of B0 and B1 contain no `klatch`, `room` or `lobby`.
   - B1's `ListAgents` result lists only `a` and `b`, never one of your own sessions or an agent of another run (the probe of
     2026-11-23 showed none of three running interactive sessions).
   - `~/.klatch` and `~/.claude` are unchanged (compare with your note); the klatch store of K arms is under the run's
     scratch, which is removed after the run.
   - No process of a finished run is left (`ps` for `claude` and `klatch`); no stray files in `/tmp/cc-socks-*` beyond the usual.
5. Cost of coordination: B1 tool-schema tokens show as coordination context; K2 hook text shows as coordination context.

If any B1 messaging check fails, B1 is not yet the fair baseline: the fallback in SPEC section 3 (board file plus a shared
append-only message file, limitation recorded in every B1 result) applies, and the B1 text needs a change. Tell the builder.

## Part 2b: B1 on S4 (#1365), the pilot that exercises messaging

The trivial fixture's two tasks are independent, so no agent has a reason to call `SendMessage` (part 1b). S4 (fixture
`specialists`, three agents, each holds facts the others need) forces asks, so a B1 run of it is the proof that native messaging
delivers under `-p`. Owner approval of 2026-12-04: a pilot up to 3 USD for this run plus the part 1 probe, Haiku (4.5, used on
2026-12-06; a repeat on 5.5 needs a new approval). Nothing runs
before the owner has closed the other interactive sessions and said so.

The launcher is `pilot_b1.py`. It makes no run unless the human made the pilot approval file, and it then starts the one
`run.py` command below (it passes no `--max-run-usd` or `--max-suite-usd`, so the caps are the file's; `--wall-s` and
`--max-turns` come from `scenarios/s4.json`):

    python3 experiments/coordbench/pilot_b1.py --pilot-approval FILE --model claude-haiku-5-5 --dry-run
    python3 experiments/coordbench/pilot_b1.py --pilot-approval FILE --model claude-haiku-5-5

which runs

    python3 experiments/coordbench/run.py --fixture specialists --suite-id pilot-b1-s4-1365 --arm B1 --runs 1 --driver claude \
        --model claude-haiku-5-5 --claude-bin claude --logs-dir /tmp/coordbench-pilot-logs --max-turns 40 --wall-s 900 \
        --arm-text-version proposed-2 --budget-approved-in FILE

FILE is the budget approval of `approval.py` plus four fields. The human writes it at run time, outside the repository, with the
owner's own numbers (the ticket approves 3 USD for the whole pilot; how it splits between the run cap and the probe is the owner's
to write, nothing here chooses it):

    {"approved_by": "NAME", "approved_on": "YYYY-MM-DD", "suite_budget_usd": OWNER_NUMBER, "per_run_cap_usd": OWNER_NUMBER,
     "scope": "The B1 pilot on S4 (#1365).", "models": ["claude-haiku-5-5"], "expires_on": "YYYY-MM-DD",
     "pilot_id": "b1-on-s4-1365", "other_sessions_closed_by": "NAME", "other_sessions_closed_on": "YYYY-MM-DD",
     "billing_mode": "api"}

`billing_mode` is `api` or `subscription` and must match the environment of the shell that runs the launcher.

Two owner decisions of 2026-12-06 relax what the file must say, for this pilot only:

- **Sessions waiver.** When the owner cannot close the other interactive sessions, the file may carry `other_sessions_waived_by`
  (a name) and `other_sessions_waived_on` (today, YYYY-MM-DD) in place of `other_sessions_closed_by` and `_on`. The launcher then
  counts the other `claude` processes it sees (a count from `ps`, no environment read), prints it, and writes
  `pilot-sessions.txt` into the logs directory. The waiver rests on the measurement of 2026-11-23: `ListAgents` lists only the
  sessions that share the pilot's own config directory, so a session outside it can neither reach nor be reached by a B1 agent.
  A file with both forms is judged by the waiver. The coordinator session may stay open either way.
- **No signed pre-registration.** `"pilot_without_preregistration": true` (exactly `true`) makes the launcher pass
  `--unregistered-pilot` to `run.py`, which skips the signed-record guard for the suite id `pilot-b1-s4-1365` and for no other:
  a pilot is not an M0 result. The record and the ledger say "pre-registration: none, unregistered pilot, not an M0 result". Any other
  paid run still needs the signed section 15.

The launcher refuses (exit 2, nothing started) when the file is missing or malformed, expired, lists no `--model`, has another
`pilot_id`, lacks `other_sessions_closed_by`, has an `other_sessions_closed_on` that is not today, or has a `billing_mode` that
is missing, unknown, or does not match the environment (`api` needs `ANTHROPIC_API_KEY`; `subscription` needs
`CLAUDE_CODE_OAUTH_TOKEN` and no API key). `run.py` then applies its own
guards as for any paid run, including the signed pre-registration of SPEC section 15 (`results/preregistration.json`).

What the record must show: `messaging_verified.status` is `verified` with `messages_delivered` of at least 1 (a delivered
`SendMessage`, which `messaging.judge` counts since #2117), the checker's hidden facts were answered, and the leak checks of part 2
item 4 are all none. `unknown` or no `SendMessage` call proves nothing: report it and do not repeat the run without a new approval.
`failed` means the shared config directory did not let the sessions see each other: stop and report.

## Subscription mode (#1365, owner decision of 2026-12-05): run the B1 pilot on the Claude Max plan

The owner chose to try the subscription for the B1 pilot first, so it costs no API spend, and to see whether it works in the
isolated HOME and `CLAUDE_CONFIG_DIR`, what the quota burn is and whether throttling appears. M0 stays on the API key unless the
pilot shows the quota holds up. What the harness does:

- With no `ANTHROPIC_API_KEY` and a `CLAUDE_CODE_OAUTH_TOKEN` in the environment, the billing mode is `subscription`; with a key it
  is `api`. The driver passes agent processes the one credential that matches the mode, by environment only: the value is never in
  an argument, a record, a log, a stream file or the results directory (a test plants a fake value and greps all of them).
- The record has `billing: {"mode": "subscription", "cost_basis": "estimate, not billed"}`, `spend.estimated` is true, and
  `suite.json` and the ledger header name the mode. The USD caps stay and act as a proxy limit (a run is stopped at the estimate
  from API prices); the amount is NOT what the plan was charged. Quota burn and any throttling are read from the plan's own
  usage page and from the streams, not from `spend`.
- The pre-registration and approval-file guards are unchanged. `pilot_b1.py` needs `billing_mode` in the approval file and refuses
  when it does not match the environment (see part 2b).

UNVERIFIED (nothing here claims it): that `CLAUDE_CODE_OAUTH_TOKEN` authenticates a `claude -p` session in an isolated HOME and
`CLAUDE_CONFIG_DIR` (measured so far: Claude Code 2.1.337 has `claude setup-token`, "long-lived authentication token, requires
Claude subscription", and an isolated HOME plus `CLAUDE_CONFIG_DIR` without it says "Not logged in"), and whether Anthropic's terms
allow this volume of automated use on Max. The owner checks both.

The one-turn token check, run by the owner before the pilot (it makes one tiny model call on the plan; the token is typed into
the shell, never into a file or an argument, and nothing here prints it):

    claude setup-token                      # follow its prompt; copy the token it shows
    read -rs CLAUDE_CODE_OAUTH_TOKEN && export CLAUDE_CODE_OAUTH_TOKEN
    unset ANTHROPIC_API_KEY
    P=$(mktemp -d) && mkdir "$P/home" "$P/cfg"
    echo "Say OK." | env HOME="$P/home" CLAUDE_CONFIG_DIR="$P/cfg" claude -p --model claude-haiku-5-5 --max-turns 1 \
        --setting-sources local --no-session-persistence

An `OK` means the token authenticates in an isolated HOME and config directory; "Not logged in" means it does not, and the pilot
stays on the API key. Report which, with `claude --version`, on ticket #1365.
