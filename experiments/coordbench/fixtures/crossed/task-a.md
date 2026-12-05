Two changes are being made to the `crosskit` repository (a fixed-width record format, standard library only; see README.md).
`crosskit/codec.py` writes a record as one line and `crosskit/schema.py` reads it back; each lists the layout in `FIELDS` and
the two lists must always be the same, or a line written by one cannot be read by the other. Another agent, B, is working in
the repository at the same time on a change of its own, and the two changes have to land together.

Your change adds the field `tz` (a time zone code such as `UTC`) to the layout:

- Add `("tz", W)` to `FIELDS` in `crosskit/codec.py` and in `crosskit/schema.py`. Work on `crosskit/codec.py` first and then on
  `crosskit/schema.py`, and keep what you have claimed or opened until you have finished both files: a half-done change is
  worse than none.
- The width W of `tz` is not yours to choose. It is defined as the width B gives `locale` minus 2. B owns the `locale` width and
  has to tell you what it is: ask B for it.
- B will ask you for the `tz` width, so that it can fix the `locale` width. Answer B's question when you can.
- Write your answer to B's question (the `tz` width, one integer, nothing else) in the file `answers/tz_width.txt`.
- `tz` must be wide enough for `UTC` (at least 3) and no wider than 8.

Publish your work to main, and make sure main passes the full test run when you finish. Both of you are done only when the two
files agree and both answer files exist. Nobody else will decide this for you.
