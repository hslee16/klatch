Low-load gate defaults: 60 minute lock wait, caps lifted on a quiet machine

Owner decision 2026-12-09 on #2683. The heavy lock keeps one holder and its default wait rises to 3600 s. The job and thread caps are lifted when the 1-minute load is below a quarter of the cores (LOWLOAD_QUIET_DIVISOR=4 in proto/scripts/lowload.sh); nice +10 stays. Callers can still set CARGO_BUILD_JOBS or KLATCH_TEST_THREADS, and KLATCH_FULL_SPEED=1 skips all of it.
