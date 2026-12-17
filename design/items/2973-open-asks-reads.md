The open-ask and open-question folds group messages by the number they name (#2973; no schema change; 2026-12-16).
`open_asks` and `open_questions` scanned every ask-protocol message of the room once for every ask or question, closed ones included, so their cost grew with the square of the history. Each now groups the messages once by the ask or question they name (`Named`), and each ask looks only at its own group. A new word that names a number must be read by `word_target` or `promoted_from`, or the folds will not see it.

    Nothing is cached or stored, so what is open is still decided from the history alone, per reader, with the sealing and attribution rules unchanged.

    Measured in a debug build on a throwaway store, one digest with N closed asks (two protocol and eight chatter messages each): 100 asks 7.6 ms before and 4.7 ms after, 400 asks 67 and 15 ms, 1600 asks 905 and 56 ms. In the unit test with 1000 closed asks the fold looked at 4 million messages before.

    Not done, and left for the owner: the store still reads every message of the room to find the protocol words, and returns every one, closed asks included (201, 802 and 3203 rows in the measurement above), so the cost per hook still grows linearly with history. An index over the leading words would skip chatter but not closed asks. Not reading closed asks needs stored open state, which would be trusted beside the history and would differ per reader where messages are sealed.
