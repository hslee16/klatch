# Cost rule for the local-model comparison (#3060, comparison L)

Registered by the owner's approval in chat on 2026-12-27 (no signature), as drafted: the bands, the 6 of 8 paired seeds and the K1P arm text. K1 and K1P run first, K2 later. The record for a run host is written with `preregister.py sign --plan COST-RULE-3060-L.md`, naming the chat approval as its source, and keeps the hash of this file; any change to it needs a new record.

## Why a cost rule

On both fixtures run so far (specialists and recovery, swift qwen4, seeds 100 to 107 and 200 to 207, same seeds in both arms), a solo agent and a git-only team (B0) complete the task in 8 of 8 cells. Pass rate cannot separate the arms. What differs is cost: B0 took about 7 to 8 times the wall time and 3.6 to 5 times the tool calls of solo. So the question for K1 and K2 is whether klatch lowers that cost at the same completion.

## Rule

- Cells: the same seeds in B0, K1, K1P and K2, N=8 per arm, a fixed cap per cell (the cap used for B0). No cell is re-run; a cell lost to a harness failure is reported and not replaced.
- Equal completion: a K arm is compared with B0 only if it completes in at least 7 of the 8 cells. Below that it is reported as less reliable than B0 and no cost claim is made.
- Primary measure: wall time to completion. Secondary: tool calls. Both come from the run record, never from an agent's own account.
- For a K arm and B0, take the ratio B0 over K of the median wall time across the cells where both completed, and the number of seeds where K was faster than B0 (paired by seed).
  - Win for K: ratio at least 1.5 and K faster in at least 6 of the 8 paired seeds.
  - No difference: ratio between 0.8 and 1.25, or fewer than 6 faster seeds.
  - Loss for K: ratio below 0.8.
  - A ratio between 1.25 and 1.5 is reported as "leans K" with no claim.
- Tool calls are held to the same bands as a check: a win on wall time with more than 1.25 times B0's tool calls is reported as a win on time only.
- Solo is the floor, not a rival: every K and B0 figure is also reported as a multiple of solo, so the cost of coordinating at all is visible.
- Pass counts, medians and the paired counts are reported as counts. N=8 makes the result exploratory; no significance claim.

## The patience arm (K1P)

Owner decision 2026-12-22: the patience rule is its own arm, not part of K1, so the pre-registered K1 comparison stays clean and the effect of the rule is measured alone.

- K1P is K1 with one rule changed: "Wait at most 60 seconds for a helper's answer; if it has not come by then, do that work yourself and go on." replaces K1's "Do not wait more than 5 minutes in total for any one result; ...". The text is `arms/K1P.md`; `arms/K1.md` is not touched, and `tests/test_k1p_arm_text.py` pins that nothing else differs.
- K1P is judged by the same rule as K1 and K2 (equal completion, the 1.5 and 0.8 bands, the 6 of 8 paired seeds), against B0 and also against K1 on the same seeds, so the effect of the rule alone is a paired K1 over K1P figure.
- Why it is worth a cell: an exploratory run on the recovery fixture (swift qwen4, N=8, a second seed set, counts only) had the rule at 227 s against 381 s median for plain K1, faster on 7 of 8 seeds, 1.43 times fewer tool calls, equal tokens; solo took 38 s. No significance is claimed, and that run did not use the pinned arm text.
- K1P is registered, so it lives in `arms/` and `run.py` accepts it. It is set up as K1 is (no klatch hooks installed).

## Decided, and still open

Decided on 2026-12-27: the bands and the paired rule as above; K1 and K1P run first and K2 later (it needs the admin identity setup, a human step).

Still open: whether a fixture where the missing information cannot travel through git is built, since on the two finished fixtures the only possible win is on cost.
