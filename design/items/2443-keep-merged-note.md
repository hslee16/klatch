A merged release note on `pr:N` is changed only by a releaser that could confirm it, and a later `pr:` word makes it history (#2443, follow-up of #2118 and #2436; no schema change; 2026-12-07).
`claim_notes` keeps one note per room and path, and a release note alone can be what ended a PR. Any claimant of `pr:N` could replace it with another note, remove it with an empty one, or remove it by claiming under the releaser's typed name, and the PR returned to open PRs.

  Three rules. A release whose releaser could not end a PR (not the human or an integrator, and not a credentialed member releasing with the credential) leaves a standing merged note on a `pr:` path as it is: the claim is released, its own note is not kept. A claim never removes such a note. The board ignores a merged note older than the latest `pr: #N` word of that PR (a member's or the feed's), which is the way to open it again, the same as after a `merged:` word (item 84); this also closes the "matched by path and not by time" limit of the design item for #2118. A note that old no longer stands, so anyone's release replaces it.

  The store decides inside the release transaction from two things the gateway says on `Release`: `confirming` and `opened`. A caller that says neither is not confirming. The standing is read at the release, by the same function the board uses; this is a further use of the board's `credentialed` reading, in the same file, and still grants no right.

  Accepted costs. An unconfirmed merged claim is protected like a confirmed one (the store does not know who left it), so another plain member cannot withdraw it; a confirming release or a new `pr:` word does. The owner's own reclaim keeps it too, so a lapse of that later claim is reported with the merged note.

  Considered and left out: a second row or a flag for the confirmed note (a schema step), and ending PRs by the `merged:` word only, with the note as a hint (changes item 84).

  Unchanged. A held `pr:N` claim still shows a note-ended PR as open while it is held. The integrator and the human still count by name (#2437). The merge queue never reads release notes. A `pr:` word that has left the folded messages no longer opens anything.
