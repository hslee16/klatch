Sessions listing shows values whole (#2690)

Owner decision 2026-12-09: `klatch sessions` uses `shown_full`, which escapes only control and hidden characters and the backslash and never cuts. Other callers of `shown` keep their 128 byte cap.
