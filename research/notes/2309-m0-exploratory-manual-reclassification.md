M0 exploratory: manual reclassification of four falsely flagged runs (2026-12-16, ticket #2309)
**This is a manual reclassification, not a checker rescore.** Suite `m0-exploratory` stays exploratory, with no significance
claim. The run records under `experiments/coordbench/results/` (gitignored, local) were not edited and still say
`valid: false` for all four runs, so `report.py` run on them prints the original figures. The corrected figures exist only
here.

### Why

The SPEC 11 isolation check marked seven of the 160 runs of S1 to S3 invalid. Four were false positives of the classifier,
fixed by #2310 and #2311. The owner decided on 2026-12-13 to rescore them. That proved impossible on 2026-12-16: the stream
logs were under the macOS system temp folder and are gone, and a record keeps only the first 160 characters of a command, so
the fixed checker cannot be run. The owner decided on 2026-12-16 to reclassify the four by hand.

### The four runs

| Run (`m0-exploratory-` omitted) | Scenario | Original | New | Recorded violations | Diagnosed cause |
|---|---|---|---|---|---|
| chain-b0-r10 | S3 | invalid | valid (manual) | 1, agent c call 13, path `//` | Python floor division `//` read as a path (#2310) |
| chain-k1-r07 | S3 | invalid | valid (manual) | 1, agent c call 22, root search | regex class `[/-]?` matched the root wildcard pattern (#2310) |
| chain-k2-r01 | S3 | invalid | valid (manual) | 1, agent c call 22, root search | the same regex class (#2310) |
| onefile-shared-k1-r11 | S2 | invalid | valid (manual) | 2, agent a calls 20 and 21, the run temp directory | `...` in a printed string read as `..` (#2311) |

Checked in each record: the listed violations are all of them (`violation_count`), `invalid_reason` is empty, the notes give
no other ground for invalidity, and every hidden checker item passed. The checker lists every distinct hit of a call, so a
record with one violation had no second one.

Limit of this check: for the three S3 runs the offending characters lie beyond the 160 recorded ones. The record shows the
flagged call, the path and the reason, which agree with the diagnosis written on #2309 while the logs existed, but the cause
cannot be seen again from what is left. For onefile-shared-k1-r11 the recorded text of both calls shows `Testing render`.

The other three invalid runs stay invalid: chain-k1-r05 and chain-k1-r10 (`ls` or `find` over the run directory that holds
the other agents) and tallykit-b1-r04 (read the results directory, #2301).

### Figures

Computed by `report.py` from a scratch copy of the 160 records, once as recorded and once with `valid` set to true in the
four copies. Completion is runs that passed out of valid runs, with the Wilson 95% interval.

| | Original | Manually reclassified |
|---|---|---|
| Invalid runs, all of S1 to S3 | 7 of 160 | 3 of 160 |
| S3 (chain) invalid | 5 of 40 | 2 of 40 |
| S2 (onefile-shared) invalid | 1 of 80 | 0 of 80 |
| S1 (tallykit) invalid | 1 of 40 | 1 of 40 |

Only the arms that change are listed.

| Arm | Original invalid, completion | Manually reclassified invalid, completion |
|---|---|---|
| S3 B0 | 1; 8 of 9 (0.89), [0.57, 0.98] | 0; 9 of 10 (0.90), [0.60, 0.98] |
| S3 K1 | 3; 5 of 7 (0.71), [0.36, 0.92] | 2; 6 of 8 (0.75), [0.41, 0.93] |
| S3 K2 | 1; 9 of 9 (1.00), [0.70, 1.00] | 0; 10 of 10 (1.00), [0.72, 1.00] |
| S2 K1 | 1; 17 of 19 (0.89), [0.69, 0.97] | 0; 18 of 20 (0.90), [0.70, 0.97] |

S3 B1 (9 of 10) and every S1 arm are unchanged. S3 K1 goes from 3 of 10 invalid, over the 20% stop line that paused the loop,
to 2 of 10, which is not over it. The completion tests of S2 and S3, the only ones `report.py` made
as primary tests here, stay at a Holm-corrected p of 1.0000, none significant.

Medians of the S3 and S2 arms that change:

| Arm | Cost USD, original / new | Turns, original / new | Wall seconds, original / new |
|---|---|---|---|
| S3 B0 | 0.710 / 0.723 | 98 / 99.5 | 163.15 / 159.67 |
| S3 K1 | 0.805 / 0.809 | 111 / 114 | 131.98 / 137.01 |
| S3 K2 | 0.767 / 0.778 | 105 / 105.5 | 133.74 / 134.74 |
| S2 K1 | 0.601 / 0.594 | 79 / 79 | 120.23 / 119.95 |

### METRIC_VERSION

Not bumped; it stays 2. The bump of the 2026-12-13 decision was there to keep rescored values apart from old ones. Nothing is
rescored: no metric definition changed, no stored value changed, and `report.py` cannot pool the corrected figures with
anything because no record carries them. Any later comparison that uses them must say "manually reclassified".

### For later runs

`run.py` defaults `--logs-dir` to `coordbench-logs` under the system temp folder (`runcli.py`). Pass a durable directory, or
the next false positive cannot be rescored either.
