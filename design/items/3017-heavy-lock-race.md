The heavy-run lock is claimed by an exclusive create of its pid file, not by `mkdir` alone (#3017, amends #2629; no schema or wire change; 2026-12-17).
The nightly gate on Ubuntu 26.04 found two build slots running at once. That release ships uutils coreutils 0.10, whose
`mkdir` checks whether the path exists, then creates it, and reports success when the create fails because the directory
appeared in between (strace shows exit 0 after `EEXIST`; about one pair in five of concurrent calls both succeeded). The
lock in `proto/scripts/lowload.sh` took that exit status as ownership.

    After `mkdir`, the holder now writes `pid` with `set -C` (noclobber, `O_EXCL`), a shell builtin, so only one shell can
    own the directory whatever `mkdir` reported. The lock's layout is unchanged, so a checkout with the older script and a
    newer one still see each other's lock (the older one keeps the defect). A script that needs an exclusive lock must not
    rely on the exit status of the `mkdir` command.

    Not covered: two waiters that both judge one stale lock can still race between the judgement and the `mv` that takes it
    over (#3018, with the other `mkdir` locks in the repository).
