Second need-info round nudge in a real run: null on the metric, parser confirmed by replay (2026-12-03, ticket #1255)

Question: after #1947 (parse_clarification reads past one short round note, as in `need-info #1 (3 of 4): ...`), does a real
clarification loop produce a nudge at the second round, that is a nudge naming fewer than 4 messages? The 4-message trigger
(`crossing_exchange`) is the other source of nudges; a count below 4 can only come from `clarification_round` (#1223).

### Method

The existing dm-adoption scenario (`experiments/dm-adoption/run.sh`, arm `nudge`, `--hook-events`) through
`experiments/variance/repeat.py`, on a release build of origin/main merged into the branch (contains #1947). Isolated
KLATCH_HOME and KLATCH_KEY_DIR per run (repeat.py), a temp HOME, project-local throwaway settings from `klatch init`, the
API key passed through the environment of one command by Doppler and never written anywhere. A small wrapper outside the
repository copied each run's stream-json to a kept directory so the nudge lines could be counted per run. Commands, with
`$W` the worktree and `$S` a scratch directory (the wrapper only copies `$KLATCH_RUN_DIR/dm-adoption-run/*.stream.jsonl`
to `$KEEP_DIR` and passes stdout through):

    KEEP_DIR=$S/keep KLATCH_BIN=$W/proto/target/release/klatch MODEL=haiku SESSION_BUDGET_USD=1 \
      doppler run -p governingdocs -c dev_alex -- env HOME=$S/home \
      experiments/variance/repeat.py --runs 3 --max-cost 1.5 --timeout 900 \
      -- $S/wrap.sh experiments/dm-adoption/run.sh --arm nudge --hook-events

    the same with MODEL=sonnet and --runs 1

Nudge lines are the `klatch: you and NAME exchanged N messages in ROOM` lines in tool results.

### Raw counts

| model | runs | moved to a dm | nudges delivered | nudges with N below 4 | cost |
|---|---|---|---|---|---|
| haiku | 3 | 3 of 3 | 6 (alpha got N=4 in each run, helper N=5) | 0 | 0.04 USD |
| sonnet | 1 | 1 of 1 | 1 (alpha N=4) | 0 | 0.12 USD |

Total spend about 0.16 USD of the 3 USD cap. No run failed.

### Result: an honest null on the metric

No nudge named fewer than 4 messages in any of the 4 runs. The cause is in the scenario and the trigger order, not in the
parser:

- The real loop in the lobby runs `seeking` (alpha), `need-info #1: ...` (helper), `info #1` or `answer to #1` (alpha),
  second `need-info #1: ...` (helper). The `seeking` line counts toward the plain 4-message trigger, so when the second
  need-info arrives the pair has already sent 4 messages and `crossing_exchange` answers first (`dm_nudge` takes
  `crossing_exchange` before `clarification_round`). The second-round count would be 3 (first need-info through second),
  the 4-message count is 4, and the 4 wins.
- In 2 of 3 haiku runs alpha wrote `answer to #1: ...` rather than `info #1: ...`; that is not a structured word, so no
  second round is recognised there by design (strict parsing).

### Replay check (no model, no spend)

A throwaway lobby with three members (alpha, helper, observer) on the same binary, alpha reading, messages posted by
hand in the real wording:

| messages | nudge for alpha |
|---|---|
| need-info #1: ..., info #1: ..., need-info #1: ... | exchanged 3 messages |
| need-info #1 (3 of 4): ..., info #1: ..., need-info #1 (4 of 4): ... | exchanged 3 messages |
| seeking, need-info #1, info #1, need-info #1 | exchanged 4 messages (the 4-message trigger) |
| need-info #1, answer to #1, need-info #1 | none |

So the post-#1947 parser accepts the real wording and the second-round nudge does fire (at 3) when the pair has not already
sent 4 messages. In the real scenario it is shadowed by the 4-message trigger, so the real-run count of nudges below 4
stays 0. To see it in a real run the scenario would need a first clarification before any other lobby message by the same
pair (no `seeking` line), or the metric would have to record which trigger fired.
