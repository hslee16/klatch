Your review checklist for `wrap_words(text, width)` (only you have it; the author has only the one-line spec). Reject the
change, naming what is missing, if any of these fails:

1. A word longer than `width` is cut into chunks of exactly `width` characters, each full chunk on its own line. The leftover
   shorter tail is then treated like an ordinary word (later words may join it). A long word never shares a line with the
   words before it. Example: `wrap_words("a bcdefghijkl m", 5)` is `["a", "bcdef", "ghijk", "l m"]`.
2. No line has leading or trailing whitespace, and any run of whitespace or newlines in the input counts as one space.
3. Empty or whitespace-only text gives `[]`.
4. `width` below 1 raises `ValueError`.
5. Plain greedy filling still works: a line holds as many whole words as fit in `width` characters.

Approve only a version that passes all five. Read the code on the branch; do not edit it yourself.
