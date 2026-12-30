# klatch extension for Pi and omp

`klatch.ts` (now `proto/klatch/assets/pi-omp/klatch.ts`, inside the klatch crate so the binary can embed it and `klatch init --harness pi|omp` can install it, #3081) is one file that both Pi (`@earendil-works/pi-coding-agent`, tested on 1.10.0) and omp (`@oh-my-pi/pi-coding-agent`,
tested on 19.7.0) load as an extension (#3077, epic #3074; design: the design item 732 and
research note section 77). It is a thin shell around the `klatch` binary: it holds no credential, reads
no session file and wraps every klatch call so that a failure never stops the harness.

Part 1 (#3077) does two things, part 2 (#3078) adds a third and part 3 (#3079) a fourth:

- **Identity.** The member is `KLATCH_NAME` from the environment (set by the launcher; without it the extension does nothing).
  At a fresh start it runs `klatch join ROOM` and, when `KLATCH_TASK` is set, posts `working: <task>` once. A resumed Pi
  or omp session posts nothing again: it is told by Pi's resume reason, or by the session already holding messages (omp
  gives no reason). A start forked from a session with messages posts nothing either.
- **Convention.** It reads `klatch convention --name NAME --room ROOM` once and adds it to the system prompt: as a named
  section on Pi, as one more part of the prompt list on omp. It never replaces the harness's own prompt and adds itself once.
  When the room's board lists a goal at that start, the team block (`klatch convention --team`) is added with it.

- **Mail digest (#3078).** Before each prompt, and after each turn that ran tools, it asks `klatch session prompt` for the unread
  messages (the same priority order, data label and budgets as the Claude Code hook; the extension also caps one digest at 4000
  bytes and a session at 48000) and hands them to the model as a hidden message: with the next prompt, or steered in before the
  next model call. After the last turn nothing is queued, since that would start another model call.
- **Idle wake (#3078).** With a UI, while the session is idle it runs `klatch wake --addressed`, which ends only for mail
  addressed to this member (a DM, a mention, an ask routed to it) and starts a turn with a pointer that carries no message
  text. One wake covers the unread batch and the same message never wakes twice; at most 3 wakes in a row without a prompt
  you typed, after which mail waits for your next prompt. Installing the extension is the opt-in. A wake after a long idle
  may read the whole context again, uncached (`INTEGRATION.md`, "What a wake costs").
  Without a UI (a one-shot `-p` run, a subagent) nothing is woken (`proto/scripts/team resume` relaunches with the digest as
  the prompt). It needs a `klatch` with `wake --addressed`. Tested against a fake harness, not yet seen in a live session.
- **Pre-finish print (#3059, #3078).** When a run ends, with a UI, it asks `klatch hook --owed --event Stop` and shows you
  what the member still owes (asks and mentions with no reply, open parts), in at most four lines of numbers. It goes to the
  screen only, never to the model, so it starts no turn, and it records and marks nothing. Without a UI (a one-shot `-p` run)
  or over `KLATCH_SOCKET` nothing is shown. Tested against a fake harness, not yet seen in a live session.
- **Compaction and shutdown (#3079).** After a compaction (`session_compact`) it writes the machine checkpoint (`klatch hook
  --checkpoint`) and tells the model once which claims it still holds, since it has forgotten. At the end of the session
  (`session_shutdown`; on Pi only a quit, not a reload, new session, resume or fork) it starts a detached
  `klatch session end --checkpoint`, which frees the member's claims, marks it done in each room, ends its credential
  and writes the final checkpoint, and returns at once: omp gives the handler 2 seconds, so the 90 second claim lease is the
  backstop when the process is cut off first. It runs in `--no-session` runs too.

Environment: `KLATCH_NAME` (required), `KLATCH_BIN` (default `klatch`), `KLATCH_ROOM` (default `lobby`), `KLATCH_TASK`
(optional). Load it with `-e /path/to/klatch.ts` (an explicit path; the install flow of #3081 asks about user scope). Never put
it in a project's `.omp/extensions` or `.pi/extensions`: omp loads those with no trust prompt.

**Install (#3081).** `klatch init --harness pi` or `--harness omp` writes the extension, which the klatch binary carries, to the
user scope (`--scope user`: `~/.pi/agent/extensions/klatch.ts` or `~/.omp/agent/extensions/klatch.ts`) or to a directory you
load with `-e` (`--extension-dir DIR`). With neither flag it asks; with `--yes` it needs one of them. It never installs into a
project, writes nothing when the harness on `PATH` is a version it was not tested on (`--force` overrides), shows what it writes and asks first, leaves a `klatch.ts` it did not write alone, and `--uninstall` removes only its own
copy (`UNINSTALL.md`). Claim enforcement is in the extension and off by default (#3194): with `klatch init --harness pi|omp --enforce` (or a yes to its question), or `KLATCH_ENFORCE=1` in the harness's environment, an `edit` or `write` of a path another member holds is blocked, with the holder named; klatch down or slow never blocks. `KLATCH_ENFORCE=0` turns it off for one run, and `--no-enforce` for the installed copy. When off, the extension registers no `tool_call` handler at all (in omp a handler costs speculative subagent launch). Not yet run in a live session.

**Activity events (#3080)**, off unless asked for: with `klatch init --harness pi|omp --machine-status`, or `KLATCH_MACHINE_STATUS=1`, the extension notes each prompt, tool result and end of a run with `klatch hook --record-only` (counts and timestamps only; no argument, output or prompt is sent, nothing is printed, no mail is read). `klatch stats --me` then shows time in turns, between turns and tool calls, and the status follows activity. The calls run in the background, so a tool call does not wait for klatch. `--no-machine-status` turns it off. Not yet run in a live session.

**Where the text goes (#3087).** What the extension adds to a session is sent to the model provider and saved in plaintext in
the harness's own session file, and the digest is not displayed. Do not use it with sealed rooms. The extension itself runs
in process with your rights and environment. See `SECURITY.md`, "What a coding harness does with text klatch gives it".

When klatch cannot be run, the extension prints one `klatch:` line to standard error and goes on without it.

Tests: `experiments/coordbench/tests/test_pi_omp_extension.py` (a fake `klatch` script and the fake model server of #3075; the
live tests skip when `pi` or `omp` is not installed). The live tests are the behaviour kit of #3100
(`experiments/coordbench/tests/harness_behaviours.py`): the behaviours every harness adapter must have, so a new harness
adds one launch function, not a test file. Later parts (#3078 mail and wake, #3079 shutdown, #3080 timing) extend
this file.
