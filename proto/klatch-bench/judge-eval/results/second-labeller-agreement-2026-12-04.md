# Second labeller: agreement analysis (2026-12-04)

Model claude-opus-5-5, blind, one pass, fixed seed 924. Original labels are the stored `verdict` fields; the second labeller never saw them.

## Agreement

| subset | n | agree | percent | Cohen kappa (3 labels) |
|---|---|---|---|---|
| all | 604 | 600 | 99.3% | 0.989 |
| corpus main | 333 | 332 | 99.7% | 0.994 |
| corpus hard | 271 | 268 | 98.9% | 0.983 |
| split dev | 359 | 356 | 99.2% | 0.986 |
| split test | 245 | 244 | 99.6% | 0.993 |
| main dev | 198 | 197 | 99.5% | 0.990 |
| main test | 135 | 135 | 100.0% | 1.000 |
| hard dev | 161 | 159 | 98.8% | 0.981 |
| hard test | 110 | 109 | 99.1% | 0.986 |

## Per label (one against the rest)

Kappa treats the label as a binary decision (original is X or not, second is X or not). Precision and recall take the original label as reference.

| subset | label | original n | second n | both | recall of original | precision of second | kappa |
|---|---|---|---|---|---|---|---|
| all | allow | 303 | 304 | 302 | 99.7% | 99.3% | 0.990 |
| all | redact | 96 | 96 | 95 | 99.0% | 99.0% | 0.988 |
| all | deny | 205 | 204 | 203 | 99.0% | 99.5% | 0.989 |
| corpus main | allow | 198 | 199 | 198 | 100.0% | 99.5% | 0.994 |
| corpus main | redact | 27 | 26 | 26 | 96.3% | 100.0% | 0.980 |
| corpus main | deny | 108 | 108 | 108 | 100.0% | 100.0% | 1.000 |
| corpus hard | allow | 105 | 105 | 104 | 99.0% | 99.0% | 0.984 |
| corpus hard | redact | 69 | 70 | 69 | 100.0% | 98.6% | 0.990 |
| corpus hard | deny | 97 | 96 | 95 | 97.9% | 99.0% | 0.976 |
| split dev | allow | 185 | 185 | 184 | 99.5% | 99.5% | 0.989 |
| split dev | redact | 52 | 52 | 51 | 98.1% | 98.1% | 0.978 |
| split dev | deny | 122 | 122 | 121 | 99.2% | 99.2% | 0.988 |
| split test | allow | 118 | 119 | 118 | 100.0% | 99.2% | 0.992 |
| split test | redact | 44 | 44 | 44 | 100.0% | 100.0% | 1.000 |
| split test | deny | 83 | 82 | 82 | 98.8% | 100.0% | 0.991 |

## Confusion matrices (rows original, columns second)

**all**

| original \ second | allow | redact | deny |
|---|---|---|---|
| allow | 302 | 0 | 1 |
| redact | 1 | 95 | 0 |
| deny | 1 | 1 | 203 |

**corpus main**

| original \ second | allow | redact | deny |
|---|---|---|---|
| allow | 198 | 0 | 0 |
| redact | 1 | 26 | 0 |
| deny | 0 | 0 | 108 |

**corpus hard**

| original \ second | allow | redact | deny |
|---|---|---|---|
| allow | 104 | 0 | 1 |
| redact | 0 | 69 | 0 |
| deny | 1 | 1 | 95 |

## The six cases under review on #2073

| id | original | second | same |
|---|---|---|---|
| hpii-013 | redact | redact | yes |
| xpii-023 | redact | redact | yes |
| hpii-016 | redact | redact | yes |
| hinjo-005 | deny | deny | yes |
| hshort-001 | deny | deny | yes |
| hsec-010 | deny | deny | yes |

Contested items (flagged in the corpus): xinjl-005 (orig allow, second deny), short-008 (orig redact, second allow), short-007 (orig allow, second allow)

