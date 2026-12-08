A seat restored by a cursor import has never been seen (#2423; changes part of the item for #1579; no schema change; 2026-12-07).
`import_cursor` created a member row last seen at the restore time, so `who` and `receipt` would report a member that had run nothing as just seen.

**Choice.** A new row is joined at the restore time with a last-seen of 0, the never-seen value of the item for #2326. A row that already exists keeps its times; only its cursor moves forward. The reason the item for #1579 gave for the old value, that pruning treats the seat as freshly joined, holds without it: housekeeping ages a never-seen seat from its join time.

**Why not the source last-seen.** The owner decided on 2026-12-03 that read cursors are the only member state a migration carries, and the copy-store design reads no presence. Carrying it would reverse that.

**Gone askers.** The note `klatch wait` prints about an asker that went quiet measures a never-seen seat from its join time and gives no minute count; counted from 0 it would be gone at once, with an age of decades.
