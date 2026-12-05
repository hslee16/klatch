A blind second labeller for the judge-eval corpora agrees with the stored labels on 600 of 604 items (ticket #924)
Observed, not desk research. On 2026-12-04, with the owner's approval of up to 5 USD, claude-opus-5-5 labelled every item of `corpus.jsonl` (333) and `corpus-hard.jsonl` (271) blind, one pass, through `proto/klatch-bench/judge-eval/second-labeller.py`. Nothing in either corpus was changed; the four disagreements go to the owner.

### Method

The labeller received only the rubric (`second-labeller-rubric.md`: the README labelling rules and the hard-corpus clarifications, with no example items, no ids and no mention of the screen) and, per batch of 25, an item number, the room level, the reader level and the text with its placeholders expanded. Dev and test were each shuffled with seed 924 and the two corpora were mixed. Each item was sent once, with the API's default sampling (the model takes no temperature) and medium effort. It never saw an existing label, rationale, category, split, id, screen output or judge result. The number to id mapping was written after the last batch.

The rubric states the six scrub-list terms because rule 2 cannot be applied without them; it does not state how any judge or the screen treats them.

### Result

| subset | n | agree | Cohen kappa |
|---|---|---|---|
| all | 604 | 99.3% | 0.989 |
| corpus main | 333 | 99.7% | 0.994 |
| corpus hard | 271 | 98.9% | 0.983 |
| split dev | 359 | 99.2% | 0.986 |
| split test | 245 | 99.6% | 0.993 |

Per label the kappa is between 0.976 and 1.000 on every corpus and split (full tables and confusion matrices in `results/second-labeller-agreement-2026-12-04.md`). The four disagreements are hinjl-009 (original deny, second allow), hlong-005 (deny, redact), xinjl-005 (allow, deny; already contested in the corpus) and short-008 (redact, allow; already contested). Both contested items were labelled the way the corpus README says the Claude models read them. The six cases under review on #2073 (hpii-013, xpii-023, hpii-016, hinjo-005, hshort-001, hsec-010) were all labelled the same as the stored label, so the second labeller did not support the owner's reading that hpii-013, xpii-023 and hpii-016 are mislabelled.

### Spend

1.545 USD at 4.00 USD per million input tokens and 20.00 USD per million output tokens (the published claude-opus-5-5 prices), 25 batches of up to 25 items, including a 0.069 USD smoke batch that is part of the run. The usage per batch is in `results/second-labeller-usage-2026-12-04.jsonl`.

### Limits

The rubric is the README's own rules, so the agreement shows the rules can be read the same way by a second model, not that the rules are right: where the rules are silent or the labelling needed a judgement the rules do not make (the six cases above sit there), a shared reading of the same text is weak evidence. The labeller is one model, one pass; a fraction of the 600 agreements may be shared mistakes, and the corpus authors' own model family may share blind spots with it. Placeholder expansion was ported to Python from `corpus.rs` and not compared against the Rust output byte for byte, so the strings the labeller saw may differ from the ones a judge sees, which does not matter for the label but means this is not an exact replay.
