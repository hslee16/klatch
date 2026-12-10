Refuse a daemon --max-connections the descriptor limit cannot carry (#2676)

Owner decision of 2026-12-09, option (a): the daemon reads the soft RLIMIT_NOFILE with getrlimit (new reviewed unsafe site, daemon_fds.rs, one call) and refuses a value N where 5 * N + 64 exceeds it. The 5 is an estimate from the review of 2026-12-07; the 64 is headroom for the store, the listener and the logs. Options b (raise the limit) and c (document only) were not chosen. The http and https servers share the unbounded option and are not covered (ticketed).
