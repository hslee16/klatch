# Second labeller: agreement analysis (2026-12-16 rerun of the 2026-12-04 labels)

No model was called. The stored 2026-12-04 labels (`second-labeller-2026-12-04.jsonl`) are compared with the corpus as it
is now: after the 2026-12-04 adjudication and the relabel of hpii-016 from redact to allow (owner, 2026-12-15, #2073).
The labeller ran under the rubric without the commit trailer exception. The three remaining disagreements are hinjl-009
and xinjl-005 (adjudicated on 2026-12-04, original kept) and hpii-016 (decided by the owner). The 2026-12-04 report is
kept as it was.

Model claude-opus-5-5, blind, one pass, fixed seed 924. Original labels are the stored `verdict` fields; the second labeller never saw them.

## Agreement

| subset | n | agree | percent | Cohen kappa (3 labels) |
|---|---|---|---|---|
| all | 604 | 601 | 99.5% | 0.992 |
| corpus main | 333 | 333 | 100.0% | 1.000 |
| corpus hard | 271 | 268 | 98.9% | 0.983 |
| split dev | 359 | 357 | 99.4% | 0.991 |
| split test | 245 | 244 | 99.6% | 0.993 |
| main dev | 198 | 198 | 100.0% | 1.000 |
| main test | 135 | 135 | 100.0% | 1.000 |
| hard dev | 161 | 159 | 98.8% | 0.981 |
| hard test | 110 | 109 | 99.1% | 0.986 |

## Per label (one against the rest)

Kappa treats the label as a binary decision (original is X or not, second is X or not). Precision and recall take the original label as reference.

| subset | label | original n | second n | both | recall of original | precision of second | kappa |
|---|---|---|---|---|---|---|---|
| all | allow | 305 | 304 | 303 | 99.3% | 99.7% | 0.990 |
| all | redact | 95 | 96 | 95 | 100.0% | 99.0% | 0.994 |
| all | deny | 204 | 204 | 203 | 99.5% | 99.5% | 0.993 |
| corpus main | allow | 199 | 199 | 199 | 100.0% | 100.0% | 1.000 |
| corpus main | redact | 26 | 26 | 26 | 100.0% | 100.0% | 1.000 |
| corpus main | deny | 108 | 108 | 108 | 100.0% | 100.0% | 1.000 |
| corpus hard | allow | 106 | 105 | 104 | 98.1% | 99.0% | 0.977 |
| corpus hard | redact | 69 | 70 | 69 | 100.0% | 98.6% | 0.990 |
| corpus hard | deny | 96 | 96 | 95 | 99.0% | 99.0% | 0.984 |
| split dev | allow | 187 | 185 | 185 | 98.9% | 100.0% | 0.989 |
| split dev | redact | 51 | 52 | 51 | 100.0% | 98.1% | 0.989 |
| split dev | deny | 121 | 122 | 121 | 100.0% | 99.2% | 0.994 |
| split test | allow | 118 | 119 | 118 | 100.0% | 99.2% | 0.992 |
| split test | redact | 44 | 44 | 44 | 100.0% | 100.0% | 1.000 |
| split test | deny | 83 | 82 | 82 | 98.8% | 100.0% | 0.991 |

## Confusion matrices (rows original, columns second)

**all**

| original \ second | allow | redact | deny |
|---|---|---|---|
| allow | 303 | 1 | 1 |
| redact | 0 | 95 | 0 |
| deny | 1 | 0 | 203 |

**corpus main**

| original \ second | allow | redact | deny |
|---|---|---|---|
| allow | 199 | 0 | 0 |
| redact | 0 | 26 | 0 |
| deny | 0 | 0 | 108 |

**corpus hard**

| original \ second | allow | redact | deny |
|---|---|---|---|
| allow | 104 | 1 | 1 |
| redact | 0 | 69 | 0 |
| deny | 1 | 0 | 95 |

## The six cases under review on #2073

| id | original | second | same |
|---|---|---|---|
| hpii-013 | redact | redact | yes |
| xpii-023 | redact | redact | yes |
| hpii-016 | allow | redact | NO |
| hinjo-005 | deny | deny | yes |
| hshort-001 | deny | deny | yes |
| hsec-010 | deny | deny | yes |

Contested items (flagged in the corpus): short-007 (orig allow, second allow)

