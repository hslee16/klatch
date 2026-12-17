# Milestone gate policy (DRAFT)

Status: DRAFT for #1379 (child of epic #1362), 2026-12-16. Not in force: three questions in section 8 wait for the owner, and
no threshold exists. Until this draft is decided and merged as policy, [SPEC.md](SPEC.md) section 10 governs, and where the two
differ the stricter rule applies. Nothing here changes what the M0 pre-registration freezes (SPEC section 15).

This document holds no thresholds. They are written into SPEC section 9, by the rule there, only after the M0 baseline exists
(#1380), from the measured B0 and B1 numbers.

## 1. Two kinds of gate run

| Run | When | Scenarios | Arms | N per arm | Results | Label |
|---|---|---|---|---|---|---|
| Quick subset | after each epic | section 2 | K2 against B1, plus the arm the epic changes | 3 | `results/epic-<ticket>/` | EXPLORATORY |
| Full suite | each release (0.2.0, 0.3.0 and onward, any beta, a 1.0 candidate) | S1 to S10, and the held-out set (SPEC 16) | per scenario, SPEC 2.2 | SPEC 6.1 | `results/release-<version>/` | as SPEC 6.1 |

- A quick subset is a smoke check. It supports no significance claim and no release claim.
- A release claim rests on the held-out scenarios, never on dev results alone (SPEC 16.4). Held-out scenarios run only in
  `release-<version>` suites.
- S8 is existence evidence (N = 3, EXPLORATORY) and needs a person for any account or login.
- K3, B1-roles, K2-nodetect and the factory arm are in a suite only when the owner approves their cost for it.
- A run of real agents costs money. No gate run starts without the owner's budget approval (SPEC section 8). An epic or a
  release without that approval records "not run" and the reason; it does not record a pass.

## 2. Which scenarios the quick subset holds

The quick subset is every scenario the epic touches. The author of the closing pull request names them, with the reason, on
the epic. A proposed guide:

| The epic changes | Scenarios |
|---|---|
| Joining, the lobby, the shared build flow, merging to main | S1 |
| Claims, overlap and overwrite protection | S2 |
| Tasks, handoff | S3 |
| Asks, answers, need-info, history search for answers | S4 |
| Deadlock and cycle detection | S5 |
| Liveness, takeover, restart, supervision | S6 |
| Context size per member (digest, `wait` output), behaviour at team scale | S7 |
| Other harnesses, adapters, `serve --stdio`, MCP | S8 |
| Durable record, resume, late join | S9 |
| Data framing of room text, the judge, clearance | S10 |

When an epic touches none of them, the default subset is open (section 8, question 2).

## 3. Before comparing two results

- Same scenario, arm, fixture hash, checker hash, `METRIC_VERSION`, arm text, model id and recorded conditions (SPEC section
  8). If one differs, the results are not pooled and the difference is not called a regression or an improvement; the older
  baseline or milestone is rerun, or the report says "not comparable".
- Every run stays in the ledger, valid or not. A suite that stopped at a cap lists what did not run.
- How long a result stays valid is open (section 8, question 1).

## 4. Regressions

The definition is SPEC section 9 rule 5: a K-arm result worse than the previous milestone's median for the same arm by more
than that arm's previous interquartile range, confirmed by the corrected test of SPEC 6.3. In a quick subset (N = 3) nothing
can be confirmed: a drop is reported as "possible regression, EXPLORATORY".

The owner decides what a regression means. Whether it blocks a release by itself is open (section 8, question 3). Whatever
the answer, a regression is listed in the release notes and gets a ticket (section 6), and the owner's decision is recorded on
the release epic.

## 5. Release notes and RELEASING.md

The release notes of each release carry a "Coordination bench" part:

- the suite id, the commit, the model ids, `METRIC_VERSION`, and N per arm;
- per scenario the primary metric, each arm's result as SPEC 6.2 reports it, and the EXPLORATORY label where it applies;
- results against klatch in the same table and words as results for it;
- what did not run and why;
- regressions against the previous release, the owner's decision on each, and the weak-result tickets.

`report.py` writes `REPORT.md`; the notes summarize it and do not restate numbers it does not hold. Everything under
`results/` except its README and `.gitkeep` is ignored by git, so the pull request that records a milestone adds its records
on purpose (`git add -f`). `report.py RESULTS_DIR --check-ledger` must pass for what it adds.

The release checklist entry is in [RELEASING.md](../../RELEASING.md), "Coordination bench".

## 6. Turning a weak or negative result into a ticket

One ticket per result, when a K arm does not beat the baselines on a primary metric (SPEC section 9 rule 6), does worse than
one, or regresses. Run the history check first. Template:

```
Title: coordbench S<n> <arm>: <metric> <weak | negative | regression>

Result: suite id, run ids, commit, model ids, METRIC_VERSION, N per arm, median and interquartile range per arm, label.
Klatch change: what in klatch is to change. "Unknown" is allowed only with the first step that would find out.
Metric it must move: scenario, metric name, direction, and the arm it is compared with.
Closing rerun: scenario, arms, N, and the suite it belongs to. The ticket closes when that rerun is recorded and the metric
moved as stated, or when the owner closes it with a reason.
History checked: queries and related numbers.
```

A rerun on a dev scenario shows the change worked where it was tuned. It is not a release claim (SPEC 16.4).

## 7. What a gate run never does

It never weakens a klatch invariant, never reads a live store, never issues a credential, uses isolated temporary stores only,
and never changes a fixture, checker or metric definition to make a result pass.

## 8. Open questions for the owner

None of these is decided. The recommendations are the coordinator's.

1. How long does a result stay valid (calendar time, number of commits, or until something frozen changes)?
   Recommendation: until a frozen fixture or metric changes. To settle with it: whether a change of checker, arm text or model
   id also ends validity (section 3 already keeps such results from being compared).
2. What is the default quick subset when an epic touches no scenario? Recommendation: S1 plus S4.
3. Does a regression block a release? Recommendation: no automatic block; it is put to the owner, who decides.

## 9. Not yet written

- Thresholds (SPEC section 9): after the M0 run (#1380).
