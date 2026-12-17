Script locks are taken and taken over under a kernel lock (#3018, follows #3017; no schema or wire change; 2026-12-17).
Two gaps were left after #3017. Two waiters in `proto/scripts/lowload.sh` could both judge one lock stale, and the one
delayed before its `mv` then moved the other's new, live lock away, leaving two holders. `proto/scripts/pr-sweep` and
`proto/scripts/gh-watch-supervise` still took ownership from the exit status of `mkdir`, which uutils reports as success to
two concurrent callers.

    All three now run the whole step (create, or judge stale and replace) under a non-blocking `flock` on a file next to
    the lock (`<lock>.flock`, `lock.flock` in the supervisor state directory), called through perl because macOS has no
    `flock` command. The kernel drops it when the process ends, so this guard is never stale and needs no takeover of its
    own. The files are left in place; removing a lock file would let two processes lock different inodes.

    The `lowload.sh` and `pr-sweep` locks keep their layout, and `pid` is written with `set -C` (noclobber), so an older
    checkout still sees them as held. The older script keeps both defects. The supervisor no longer uses the `lock.gate`
    directory. Where perl is missing, `lowload.sh` and the supervisor run the step unguarded; `pr-sweep` already needs perl.
