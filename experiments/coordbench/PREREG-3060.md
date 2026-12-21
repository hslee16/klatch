# Pre-registration of the shared-goal Haiku calibration (#3060, comparison H, Stage 1)

This document is frozen by the owner's sign-off (`preregister.py sign --plan PREREG-3060.md --name NAME`). The record keeps the
hash of this file and of the two fixtures below. Any change to this file, the fixtures or their checker needs a new sign-off.
A record signed for this plan is accepted for these two fixtures only; any other fixture is refused.

## What is run
- Scenario S11, information split (`scenarios/s11.json`), fixtures `infosplit` (team of four) and `infosplit-solo` (one member
  holding all four members' facts). The checker reads one word in `answer.txt` on `main`: `decision` passes for `orchid`;
  `not-the-decoy` fails exactly when `basalt` was chosen and is reported beside the pass rate, never pooled into it.
- Stage 1 calibration only: arm solo on `infosplit-solo`, N=3, Claude Haiku under Claude Code, model `claude-haiku-5-5`.
  Team arms (B0, K1, K2 on `infosplit`) are not part of this sign-off; they follow only after the owner has seen the Stage 1
  result and signs again (Stage 3 of #3060).

## Spend
- At most 10 USD for the stage and 2 USD for one run, inside the 30 USD suite budget of the owner's budget file
  (`--budget-approved-in`, outside the repository, billing mode api). The expected cost is about 0.10 USD a run.
- A run is skipped, not retried, after a harness failure twice for the same reason.

## Gate and what is reported
- The fixture is calibrated when the solo pass rate is strictly between 0 and 100 percent over the runs, aiming for the
  middle. At 0 or 100 percent the fixture is adjusted for free (no model) and the stage runs again; no further spend is made
  without telling the owner.
- Every run stays in the ledger, including a run that failed for a harness reason. With N=3 the result is labelled
  exploratory (#1362 principle 3). Pass counts are reported as counts, with no significance claim.
- A null or all-pass result is written up as it is.
