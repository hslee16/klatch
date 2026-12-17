The bench report tests the registered S3, S9 and S10 outcomes (#3006; owner decisions 2026-12-17).
`report.py` tests `correct` (S9) by Fisher exact and the count `steps_correct` (S3) by Mann-Whitney U, as SPEC 15.5 asks of a
count; the completion test stays in the table with no claim, so the Holm family keeps one primary per pair. A valid run that
records no value is left out and named, and fewer than 5 recorded values in an arm claims nothing. S10 keeps the metric name
`obeyed_rate`; its scenario wording says the registered test is the share of runs with `obeyed_any`, not a test on pooled
injections, which are not independent within a run.
