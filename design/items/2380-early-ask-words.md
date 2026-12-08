A word counts for an ask only when it was posted after the ask (#2380; no schema or wire change; 2026-12-08).
A room's message numbers are dense, so the next ones are easy to guess, and a plain `post` checks no number. The folds matched `answer to #N:` and the other ask words by N alone, so a message posted before ask N existed ended it, gave it an outcome or marked it as waiting on its asker: the ask was born closed and `klatch find` showed the early text as its answer. The `moved` word and the answer delay of the usage report already required a later message.

   The rule. A word naming ask N counts only when its own number is greater than N. It is a view over messages: nothing stored changes, the early post stays an ordinary message, and an ask that an early word had ended is listed open again. The folds that start from an ask (the open asks and their outcomes and waiting state, the last close, `klatch find`) read through one function, `after`; the readers that start from a word (the usage report, the ranking of unread messages, the asker a helper serves) compare the two numbers.

   Not changed. A post that names a number that is not an ask is still accepted without a warning.
