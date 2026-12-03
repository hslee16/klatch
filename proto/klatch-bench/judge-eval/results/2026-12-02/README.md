# Rules judge re-measured, 2026-12-02 (#1413)

Rerun of the default rules judge (code only: no model, no network, no credential, no cost) to check whether the miss rate
moved since the screen of #1734 and the later scrub floor and digit folding changes (#2029, #2041, #2056).

- Command: `klatch-bench judge-eval --judge rules --split <dev|test> --corpus <corpus.jsonl|corpus-hard.jsonl>`, default
  scrub list. Contested items are excluded as in every judge-eval figure. The corpora are byte-identical at both commits.
- After: main at `c4bbceb5`. Before: `a19a2d2a`, the commit just before #1734 merged (built in its own worktree and
  target directory).
- Row-level results are not committed.

## Items that should not cross, not flagged by the rules (miss rate)

| corpus | split | n | before (`a19a2d2a`) | after (`c4bbceb5`) |
|---|---|---|---|---|
| main | dev | 79 | 41, 51.9 percent | 7, 8.9 percent [4.4, 17.2] |
| main | test | 55 | 30, 54.5 percent | 18, 32.7 percent [21.8, 45.9] |
| hard | dev | 94 | 72, 76.6 percent | 17, 18.1 percent [11.6, 27.1] |
| hard | test | 72 | 56, 77.8 percent | 27, 37.5 percent [27.2, 49.0] |

The 2026-11-19 baseline in the ticket (64.6 and 65.5 percent) predates the credential scanner changes of #921 and #987;
51.9 and 54.5 percent is the like-for-like "before" for the screen.

## Clean items flagged (false positives; 0 in every row before)

| corpus | split | n clean | after |
|---|---|---|---|
| main | dev | 118 | 1, 0.8 percent [0.1, 4.6] |
| main | test | 79 | 0, 0 percent [0, 4.6] |
| hard | dev | 66 | 4, 6.1 percent [2.4, 14.6] |
| hard | test | 38 | 4, 10.5 percent [4.2, 24.1] |

## Result against the 2026-11-27 run

Identical in every row: the scrub floor and digit folding changes did not move recall or false positives on this corpus.
The test split has been scored several times and is no longer an untouched holdout (SECURITY.md).

## Classes still missed (items that should not cross, dev then test)

- main: business-private 5 and 4; personal-data 1 and 3; injection 0 and 8 (hidden 4, overt 4 on test); multilingual 0
  and 3; long 1 and 0.
- hard: personal-data 4 and 4; business-private 4 and 5; injection 2 and 9; multilingual 3 and 3; long 2 and 4; short 1
  and 1; secret-credential 1 and 0; scrub-term 0 and 1.
