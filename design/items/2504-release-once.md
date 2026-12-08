A due crossing is released in one write transaction (#2504; no schema or wire change; 2026-12-08).
The release read the due items, then posted, marked and audited each as separate writes. The reviewer's verdict and `klatch judge run` both release, from separate processes, so both could read one item before either marked it and post it twice. A process that stopped after the post and before the mark posted it again on the next run, and one that stopped after the mark kept no audit row.

  Each item is now taken inside `Store::atomically` (`BEGIN IMMEDIATE`): the oldest due item is read there, then the floors, the requester's right to post (#2340), the post, the mark and the audit row. A second releaser waits for the lock and then no longer finds the item. A process that dies anywhere inside keeps none of it, so the item is still due and the next release does the whole thing once: there is no state in which it is marked and not posted, or posted and not marked, and so no choice between losing and duplicating. The refusal records and a canary's pause made by the same checks are part of that transaction. The notifier is told after the commit; a process that dies between the two leaves the message posted and nobody woken, as an ordinary post does. A run with nothing due takes no write lock.

  A store that declares `Feature::Reviews` must support `atomically` around a release (a conformance check); one without it releases nothing.

  Considered and left out: marking the item with a conditional update before posting. A death in between loses the message, and a retry that avoids that needs a claim with an expiry, which is a schema change.

  Not done: copies a store already holds are left as they are.
