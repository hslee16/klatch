Sustained load measurement for #2973: what the numbers say about stored open state, forced checkpoints and hook give-up (2026-12-17, ticket #2973)
The owner decided on 2026-12-17 that stored open state for asks, forced WAL checkpoints and hook give-up or coalescing change only if a sustained load measurement shows the need. This is that measurement, taken after #2982, #2997, #3002, #3012, #3024 and the working-room leave (klatch at 98e014c5, schema 56). Nothing was implemented.

### How it was run

The bench (`klatch-bench`, layer `scale`) has two scenarios. `many_members_keep_acting_for_a_while` (#2768) now prints one line per 10 s window on standard error (hook p50, p95, p99 and max, commands and hooks alive, peak hooks alive, hooks that started while the same member's previous hook still ran, failures and lock failures, write-ahead log peak, store size, asks closed, and the time of `asks`, `board` and the session digest of a viewer taken under the load); `KLATCH_SCALE_ANSWER=1` answers asks (a different member in the room, every fourth with the `ask-N` working room joined first). `reads_as_closed_asks_accumulate` removes the load and times the reads as closed asks accumulate (median of 5, one ask kept open). Command used: `KLATCH_SCALE_ANSWER=1 KLATCH_SCALE_MEMBERS=300 KLATCH_SCALE_SECS=600 KLATCH_SCALE_PERIOD_MS=5000 klatch-bench --json out.json keep_acting`, and `KLATCH_SCALE_ASKS=10000 klatch-bench reads_as_closed`.

Setting: Apple M3 Pro, 12 cores, 18 GiB, macOS, release build with the test-clock feature (clock not set), throwaway store in a temp home per run, scripted members (processes named by `KLATCH_NAME`, not registered sessions, no model), through `build-slot`. Other work shared the machine; load average 2 to 7 around the runs. Mix as in #2768: 10% posts, 4% claims, 2% asks, the rest PostToolUse hooks with machine status; 4 rooms and the lobby. Bounds: at most 500 members, run stops at 500 commands alive. Runs: 300 members for 600 s at 60 actions/s with and without answering, 500 members for 300 s at 125/s, 500 members for 180 s at 200/s (the rate of the 1000 member run of #2768; 1000 members cannot be set, the bench caps at 500). The ladder took 20 minutes for 10000 asks and answers.

### Sustained runs

| run | actions | failed | hooks p95 / p99 / max (whole run) | hooks alive, peak | WAL peak | store at end | closed asks |
|---|---|---|---|---|---|---|---|
| 300 members, 60/s, 600 s, answering | 36359 | 0 | 21 / 26 / 350 ms | 16 | 1.6 MB | 13.9 MB | 716 |
| 300 members, 60/s, 600 s, no answers | 36177 | 0 | 23 / 25 / 68 ms | 3 | 0.3 MB | 13.6 MB | 0 |
| 500 members, 125/s, 300 s | 37776 | 0 | 23 / 26 / 70 ms | 6 | 2.0 MB | 22.6 MB | 746 |
| 500 members, 200/s, 180 s | 36230 | 0 | 89 / 282 / 1936 ms | 52 | 5.3 MB | 21.6 MB | 712 |

The 300 member, 10 minute run degraded every time in #2768 (p95 over 1 s at about 9 minutes, one run with 112 failures); it is now flat: window p95 17 ms at the start and 21 ms at the end, no failure. The write-ahead log never passed 5.3 MB (150 MB at 1000 members before) and is gone at the end of every window. The 200/s run is the one that falls behind in part: window p95 13 ms at 10 s, 42 ms at 100 s, 329 ms (p99 883 ms) at 140 s with 52 hooks alive, then 126 and 225 ms; it did not run away and nothing failed. Hooks that started while the same member's previous hook was still running: 0 in every window of every run (each member acts once per 2.5 to 5 s). Viewer reads under load: `asks` 10 to 40 ms and `board` 14 to 29 ms throughout (one 187 ms in the 200/s run); the session digest 48 to 64 ms at 300 members, 70 to 92 at 500 and 71 to 239 at 200/s, flat over the run at the lower rates.

### Reads as closed asks accumulate (no load)

| closed asks | asks | board | hook, nothing new | hook, one new message | SessionStart digest | store |
|---|---|---|---|---|---|---|
| 0 | 10.8 ms | 13.7 | 11.5 | 11.5 | 13.9 | 0.4 MB |
| 1000 | 16.3 | 20.3 | 23.4 | 24.3 | 26.1 | 1.3 MB |
| 2500 | 26.8 | 30.2 | 40.7 | 39.9 | 41.1 | 2.8 MB |
| 5000 | 37.3 | 40.9 | 70.3 | 69.6 | 73.5 | 5.1 MB |
| 10000 | 74.4 | 77.4 | 142.6 | 146.4 | 160.8 | 9.8 MB |

Output sizes stay flat (digest 6000 bytes, board about 1.1 KB), so the cost is reading, not printing. A hook costs about 13 ms more for every 1000 closed asks, linear and unbounded. Read in rooms of one open ask, which every row has.

### Verdict per item

1. Stored open state for asks: the numbers show the need, over a long life rather than in ten minutes. The cost of every hook, `asks`, `board` and digest grows linearly with closed asks (hook 11.5 ms at none, 70 ms at 5000, 143 ms at 10000). The sustained runs close only 700 asks in 10 minutes, so they stay at 20 ms; at that rate (1.2 asks/s over 300 members) a store reaches 5000 closed asks in about 70 minutes of traffic, where a hook costs 70 ms and 60 hooks a second need about 4 cores for hooks alone. Not shown: a sustained run at that store size (the ladder is unloaded; a hook under load costs more than idle).
2. Forced WAL checkpoints: not shown. The log peaked at 5.3 MB at 200 actions/s and fell to zero between windows in all four runs, because hooks no longer overlap for long. The 150 MB growth of #2768 needed 1000 hook processes alive; the highest here was 52. Not shown at a rate above 200/s or for longer than 10 minutes.
3. Hook give-up or coalescing: not shown. No hook or command failed in 147000 actions, no lock failure, no hook overlapped its own member's previous one (so coalescing per member would have changed nothing), and the pile at 200/s (52 alive, p99 0.9 s) drained by itself. The bench cannot set more than 500 commands alive, so the 1000 member case (over 1000 processes) is not repeated; whether the pile drains at 400/s is unknown.

### Not measured

A sustained run at a store already holding thousands of closed asks (item 1 would show its own cost under load); runs over 10 minutes; Linux; the rates above 200 actions/s; sessions with registry records (fake harness sessions poll their shell every 20 ms and would add load of their own at this size).
