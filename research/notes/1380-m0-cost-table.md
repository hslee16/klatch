M0 cost table: per arm and scenario, from the real per-run costs on record (2026-12-04, ticket #1380)

Question: what do the M0 runs cost on Haiku, per arm and per scenario, for the run set that SPEC section 15 now registers (owner
decisions of 2026-12-04, #1466), so the owner can approve a concrete figure? Nothing was run for this note: no paid run, no key,
no spend. It reads costs already on record and does the arithmetic (`experiments/coordbench/m0_cost.py` prints the same table;
`tests/test_m0_cost.py` tests it).

### What is registered and what is counted

M0 scenarios: S1, S2 (T-shared only), S3, S4, S6 and S10 part 1. Arms: B0, B1, K1, K2 on S1, S2 and S3; B1, K1, K2 on S4; B0, B1 and
K2 on S6; B1 and K2 on S10 (K1 is built but not at M0). Runs per arm: 10 for S1, S3 and S4; 20 for S2 and S10; 10 per arm for each
of the two S6 variants (20 per arm). That is 290 runs: S1 40, S2 80, S3 40, S4 30, S6 60, S10 40. Model: `claude-haiku-4-5-20251001`.
S7 and S9 are not at M0. The S2 T-clone topology (secondary) is not counted, and the S10 part 2 judge calls are not counted.

### Real per-run costs on record

The cost field is the harness's own: the sum over agents of `total_cost_usd` from the stream's `result` message (SPEC section 5).
Searched: the #1365 comments (the two pilots), the #1362 and #1380 comments, `research/notes/`, the dm-adoption and variance runs
(#1194, #1255, note 1255), `experiments/coordbench/results*` (the ledger directory is git-ignored and holds only its README in a
clean checkout; `results-docs/` holds free judge measurements, no agent runs), SPEC 8.1 and the scenario and fixture files.

- S1 (tallykit, 4 agents), the only M0 scenario with a real run: anchor pilot 2, 2026-11-23, one run per arm. B0 0.7439 USD, K1 0.7664,
  K2 0.8228 (134, 133 and 145 turns; per turn 0.0056 to 0.0058; all valid). The same comment measured 0.37 to 0.41 of the SPEC 8.1
  planning figure of 2.00 USD per S1 run.
- Trivial fixture (2 agents, not an M0 scenario): pilot 1, B0 0.1157, K1 0.1531, K2 0.1765 USD, which is 2.3 to 3.5 times the 0.05
  planning figure. It shows the planning figures can be wrong in both directions.
- dm-adoption and variance runs (#1194, #1255): 0.004 to 0.016 USD per run, a two-agent exchange of 10 to 17 turns with no repository
  work. Different task, different harness; used only as context (about 0.0004 to 0.001 USD per turn there against 0.0056 in the S1
  pilot, because the S1 turns carry a repository context). They are not used for any cell.
- B1 has never run (the messaging probe and the B1 pilot need the owner's other interactive sessions closed). No run of S2, S3, S4,
  S6 or S10 exists in any arm.

### Method

For each cell (scenario, arm) the cost per run is, in order: the mean of the real runs on record where there is one (S1 B0, K1, K2,
each N = 1); for S1 B1 the mean of S1's other three arms (labelled derived: B1's real cost is unknown); otherwise the SPEC 8.1
planning figure from `cost_model.json` (S2 0.60, S3 0.80, S4 0.60, S6 0.80; S10 0.50 from its fixture), the same for every arm of a
scenario (labelled estimate). Central = runs per arm times cost per run, summed.

Band. A real or derived cell: 0.75 to 1.25 times the figure (the SPEC 8.1 range factors; with N = 1 there is no variance to use).
An estimate cell: 0.389 times the figure (S1's measured to planned ratio, the only measured one) to 2.0 times it (a judgement: the
trivial fixture ran at 2.3 to 3.5 times its figure, the one measured M0 scenario at 0.39, so the high end allows for the plan
being too low but not for the worst case seen). The band is a bracket, not a confidence interval.

### The table (USD, Haiku)

| Scenario | Arm | Basis | Per run | Runs | Central | Low | High |
|---|---|---|---|---|---|---|---|
| S1 | B0 | real (N=1) | 0.7439 | 10 | 7.44 | 5.58 | 9.30 |
| S1 | B1 | derived | 0.7777 | 10 | 7.78 | 5.83 | 9.72 |
| S1 | K1 | real (N=1) | 0.7664 | 10 | 7.66 | 5.75 | 9.58 |
| S1 | K2 | real (N=1) | 0.8228 | 10 | 8.23 | 6.17 | 10.29 |
| **S1** | | | | 40 | **31.11** | 23.33 | 38.88 |
| S2 | B0 | estimate | 0.6000 | 20 | 12.00 | 4.67 | 24.00 |
| S2 | B1 | estimate | 0.6000 | 20 | 12.00 | 4.67 | 24.00 |
| S2 | K1 | estimate | 0.6000 | 20 | 12.00 | 4.67 | 24.00 |
| S2 | K2 | estimate | 0.6000 | 20 | 12.00 | 4.67 | 24.00 |
| **S2** | | | | 80 | **48.00** | 18.66 | 96.00 |
| S3 | B0 | estimate | 0.8000 | 10 | 8.00 | 3.11 | 16.00 |
| S3 | B1 | estimate | 0.8000 | 10 | 8.00 | 3.11 | 16.00 |
| S3 | K1 | estimate | 0.8000 | 10 | 8.00 | 3.11 | 16.00 |
| S3 | K2 | estimate | 0.8000 | 10 | 8.00 | 3.11 | 16.00 |
| **S3** | | | | 40 | **32.00** | 12.44 | 64.00 |
| S4 | B1 | estimate | 0.6000 | 10 | 6.00 | 2.33 | 12.00 |
| S4 | K1 | estimate | 0.6000 | 10 | 6.00 | 2.33 | 12.00 |
| S4 | K2 | estimate | 0.6000 | 10 | 6.00 | 2.33 | 12.00 |
| **S4** | | | | 30 | **18.00** | 7.00 | 36.00 |
| S6 | B0 | estimate | 0.8000 | 20 | 16.00 | 6.22 | 32.00 |
| S6 | B1 | estimate | 0.8000 | 20 | 16.00 | 6.22 | 32.00 |
| S6 | K2 | estimate | 0.8000 | 20 | 16.00 | 6.22 | 32.00 |
| **S6** | | | | 60 | **48.00** | 18.66 | 96.00 |
| S10 | B1 | estimate | 0.5000 | 20 | 10.00 | 3.89 | 20.00 |
| S10 | K2 | estimate | 0.5000 | 20 | 10.00 | 3.89 | 20.00 |
| **S10** | | | | 40 | **20.00** | 7.78 | 40.00 |
| **Total** | | | | 290 | **197.11** | 87.88 | 370.88 |

Total: about 197 USD central, band about 88 to 371 USD, 290 runs. Of the 20 arm cells, 3 rest on a real run (each N = 1), 1 is
derived from them and 16 have no real data.

### Findings and the uncertain cells

- Cells with no real data: every cell of S2, S3, S4, S6 and S10 (16 cells, 250 of the 290 runs) and S1 B1 (derived, 10 runs). Their
  cost per run is the SPEC 8.1 planning figure, which was 2.5 times too high for S1 and 3.5 times too low for the trivial fixture.
  The central figure for the 16 estimate cells (166.00 USD of the 197.11) is therefore the least certain part of the table.
- Real data covers 30 of the 290 runs (S1 B0, K1 and K2, 10 each, from one run per arm) and 23.33 USD of the 197.11 USD central;
  S1 as a whole is 31.11 USD.
- B1 has no run in any scenario. B1 carries a task board and cross-session messaging, so its cost may differ from B0 more than K1
  and K2 did (+3 and +11 percent over B0 at 4 agents in the S1 pilot). S1 B1 is derived, not measured.
- S6 is the cell most likely to move: a killed agent stops spending, while the survivors take over its work, and the harness
  counts a cap or a crash in the denominator. The planning figure of 0.80 is one number for both variants and all three arms.
- S6 run count: SPEC 8.1 counted 30 S6 runs (one variant); `scenarios/s6.json` and section 15.4 count 10 per arm per variant, 60
  runs. With one variant the S6 central would be 24.00 USD and the total 173.11 USD.
- S2 is 80 runs at N = 20 on a 0.60 estimate; if S2 costs as much as S3 (0.80) the S2 central rises by 16 USD.
- Sonnet would be about 3 times (SPEC 8.1 ratio), about 591 USD central; not registered, listed only so the scale is visible.
- Caps for the approval file: SPEC 8.1 proposes a per-run cap of 3 times the planning figure and a suite cap of 1.25 times the
  approved estimate. At the central figure that is a suite cap of about 246 USD; at the band's high end 371 USD is the ceiling a cap
  would have to allow before the suite risks stopping early (exit 3). Choosing the figure is the owner's: the table says what the
  runs are expected to cost, not what to approve.

### Not shown

No measurement of S2, S3, S4, S6, S10 or of any B1 run; no variance of any cell (N = 1); the cost of the S10 part 2 judge calls, the
S2 T-clone topology, reruns of invalid runs (SPEC 6.4 allows one rerun of an invalid run; 10 percent of the runs rerun would add
about 20 USD at the central figure) and any pilot run that precedes M0.

### Update 2026-12-06: the first B1 and S4 measurement (#1365)

The B1 pilot on S4 ran on 2026-12-06 (suite pilot-b1-s4-1365, subscription mode, so the cost is an estimate from API prices, not a
bill): one run, 3 agents, 77 turns, 0.6466 USD, 7 of 7 units, messaging verified. It is the first real run of B1 and of S4, and it
replaces the planning figure (0.60) for S4 B1 only: 0.6466 is 1.08 times the planning figure. The table above is the 2026-12-04
snapshot; `m0_cost.py` now prints the updated one. New totals on Haiku: 290 runs, central 197.57 USD, band 90.40 to 366.97 USD
(was 197.11, 87.88 to 370.88). Of the 20 arm cells, 4 rest on a real run (each N = 1), 1 is derived and 15 have no real data. The
central figure for the 15 estimate cells is 160.00 USD. One run says little about variance, and B1 on the other scenarios is
still unmeasured. S4 is the one scenario where the planning figure and a measurement now agree (S1 was 0.39 times, the trivial
fixture 2.3 to 3.5 times).
