# Pre-registration of the shared-goal Haiku calibration (#3060, comparison H, Stage 1)

This document is frozen by the owner's approval in chat (the record is written with `preregister.py sign --plan PREREG-3060.md
--name NAME`, naming the chat approval as its source). The record keeps the hash of this file and of the two fixtures below. Any change to this file, the fixtures or their checker needs a new record, written from the owner's chat approval of the change.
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

## Revisions
- 2026-12-20, first calibration: 3 solo runs of the original `infosplit-solo` (three options, twelve facts) passed 3 of 3 for 0.0132 USD in
  total, so the gate (strictly between 0 and 100 percent) was not met: a lone agent solved the fixture at once. Per the gate, the
  fixture was made harder for free, without a model: six options, eight scored facts per member (32 in all), two unscored NOTE lines
  per member that sound like facts, a decoy that leads three of the four single views by one to three points, and the right
  option ahead by eight points only in the sum of all four views. The checker is unchanged. The stage runs again on the new fixtures
  within the same caps (N=3, at most 10 USD for the stage in all, the first calibration's 0.0132 USD counted).
- 2026-12-20, second calibration: 3 solo runs of the six-option fixture passed 3 of 3 for 0.0115 USD in about 13.5 seconds each, so the
  gate was not met again (stage spend so far 0.0247 USD of the 10 USD cap). The fixture was made harder again for free: ten options,
  about 40 scored facts per member (159 in all), eight NOTE lines per member, basalt still leading three of the four single views and
  orchid still ahead only in the sum (15 against 11). The checker is unchanged. The stage runs a third time on the new fixtures within
  the same caps, authorised by the owner's chat approval of 2026-12-20 ("go ahead", then "you can just do what I tell you to do").
- 2026-12-20, third calibration: 3 solo runs of the ten-option fixture (159 scored facts) passed 3 of 3 for 0.0201 USD (16 to 26
  seconds each; stage spend 0.0525 USD of the 10 USD cap). The gate was not met a third time. By the rule above, an all-pass result
  is written up as it is: a solo Haiku adds up even 159 facts reliably, so on this fixture the solo arm leaves no room for a team to
  beat it, and a comparison H on `infosplit` would say little. No further hardening of the same shape is planned; the next step
  (a different task shape where the facts cannot be summed in one pass, or going straight to the team arms for the record) needs
  the owner's decision.
