A native-installer Claude Code on Linux (2026-12-05, Claude Code 2.1.337, Debian 12 aarch64 in a Docker container, ticket #797 item 2)
The native copy was installed in a throwaway `debian:12-slim` container (linux/arm64, Docker 29.8.2, kernel `Linux 7.0.14-linuxkit aarch64`, `ps from procps-ng 4.0.2`) with the official installer (`curl -fsSL https://claude.ai/install.sh`, read before it ran: it downloads from `downloads.claude.ai`, checks a sha256 and installs under `$HOME`). It ran as an unprivileged user with a private HOME. No login, no model key and no environment variable of the host's entered the container; the TUI was driven through tmux and no prompt was sent. The container was removed afterwards. Everything below is measured unless marked not verified. The run did not use `proto/linux-discovery/run.sh`, which runs the unit tests, not Claude Code.

### Install
- `claude --version` printed `2.1.337 (Claude Code)`. `~/.local/bin/claude` is a symlink to `~/.local/share/claude/versions/2.1.337`. `ps` reads the binary as a plain executable; `/proc/<pid>/exe` is not readable by the observing user.

### When the registry file appears (no login needed)
- On a fresh HOME the first screen is the theme chooser, then the login chooser. At both, `~/.claude/sessions/` held only `<pid>.<hash>.key` (106 bytes, never opened) and no `<pid>.json`.
- With `~/.claude.json` pre-seeded as `{"hasCompletedOnboarding":true,"theme":"dark"}` the login chooser is skipped; after the folder trust prompt the REPL shows `Not logged in · run /login`, and `<pid>.json` was there (561 bytes) next to the key. So the record needs the REPL, not a login. Before the REPL, klatch finds no record for that pid (a miss, not an error). At the folder trust prompt the record was also absent (only the `.key` file).

### The record (pid 3496, started by the `claude` link)
`{"pid":3496,"sessionId":"c98a6fa0-...","cwd":"/home/tester/work","startedAt":1796466682083,"procStart":"42176","version":"2.1.337","peerProtocol":1,"peerFeatures":["notify_idle","reply_across_default_dirs","artifact_yield"],"kind":"interactive","entrypoint":"cli","pidDomain":"linux::pid:[4026532692]","asksForConvertedSkills":null,"tmux":"c:@0.%0","messagingSocketPath":"/tmp/cc-socks/3496.sock","name":"work-d3","nameSource":"derived","nameSince":...,"status":"idle","updatedAt":...,"statusUpdatedAt":...}`
- It matches section 59: `pidDomain` is `linux::pid:[<inode>]` and equals `readlink /proc/3496/ns/pid` (`pid:[4026532692]`); `procStart` is `"42176"` and equals field 22 of `/proc/3496/stat` (`getconf CLK_TCK` printed 100). `TZ=UTC ps -o lstart= -p 3496` printed `Sat Dec  5 10:31:08 2026`, while the record carries ticks, as in 59.1. New since 59: a `tmux` field (`c:@0.%0`) appears when the session runs under tmux, and `asksForConvertedSkills` is `null`. Both are extra fields klatch does not read.

### The process table (started by the `claude` link)
- `ps -o comm= -p 3496` and `/proc/3496/comm` both printed `claude`; `ps -o args=` printed `claude`; `/proc/3496/cmdline` is `claude`. No `node` wrapper. Tree: `sleep(1) > tmux: server(3493) > sh -c claude(3494) > claude(3496)`.
- `ps -A -o pid=,ppid=,state=,time=` gave `3496 3494 S 00:00:01`, `ps -o etime= -p 3496` gave `00:36` and then `00:38` two seconds later. The `state=` column is `S` for this session (the multi-letter `Ssl` of 59.1 is the `stat` column; `state=` is one letter). No `I`, `D` or `S<` was seen.

### Mismatch found: started by the resolved path, `comm` is the version
- Started as `~/.local/share/claude/versions/2.1.337` (the file the link points at), the record was the same shape (pid 3651, `procStart` `"46892"`, equal to `/proc/3651/stat` field 22), but `ps -o comm= -p 3651` and `/proc/3651/comm` printed `2.1.337`, and `ps -o args=` printed the full path. `comm` is the base name of the path given to `execve`, so it is `claude` only when the program is started by the `claude` link.
- `is_claude_code` accepted only a last path part of exactly `claude` (or `claude ` plus a title), so that session read as `NotHarness`: discovery and the ancestry walk would not see it. How often a real session is started by the resolved path (an editor integration, a wrapper that resolves the link, a background child that re-executes itself) is not verified; the background `kind` was not observed here.
- Handled in this change: a test with the observed text, and `is_claude_code` also accepts a bare `X.Y.Z` (optionally `-suffix`) and a path that ends in `claude/versions/X.Y.Z`. A bare version has no directory on Linux, so it cannot be checked further; the registry record for the pid is still compared (`pidDomain`, `procStart`) before a session counts as live.

### Not verified
npm install on 2.1.337 (section 59 used 2.1.334), WSL 2, native x86_64 hardware, a hook run by Claude Code itself, a background session, a pid namespace boundary, and `ps` on busybox with the native copy.
