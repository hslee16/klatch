// klatch extension for Pi and omp, part 1 (#3077): member identity and the convention text.
//
// One file for both harnesses. It is a thin shell around the `klatch` binary: it holds no credential, reads no session file,
// and every klatch call is bounded and wrapped, so a failure never stops the harness. Only syntax that Node can strip is
// used, so the file can also be loaded outside the harness (the tests do).
//
// Environment (set by the launcher):
//   KLATCH_NAME  the member name. Without it the extension does nothing at all.
//   KLATCH_BIN   the klatch binary (default `klatch` on PATH).
//   KLATCH_ROOM  the room (default `lobby`).
//   KLATCH_TASK  one line naming the task; posted once as `working: <task>` at a fresh start (not on resume).
//   KLATCH_ENFORCE  `1` turns on claim enforcement (#3194): an `edit` or `write` of a path another member holds is blocked. Any
//                other value turns it off, which registers no `tool_call` handler at all (in omp a handler costs speculative
//                launch). Unset, it is what `klatch init --harness` chose (ENFORCE_BY_DEFAULT below).
//   KLATCH_MACHINE_STATUS  `1` reports activity (#3080): turn start, each tool result and turn end, as the record-only hook
//                runs that `klatch stats --me` reads, and the `working (auto)`/`idle (auto)` status. Never an argument,
//                output or prompt. Any other value is off; unset, it is what `klatch init --harness` chose.
import { execFileSync, spawn, spawnSync } from "node:child_process";

const MARKER = "[klatch convention";
const CALL_TIMEOUT_MS = 5000;
// The claim check before an edit: omp fails a tool_call handler closed after 30 seconds and Pi has no limit, so this is short.
const ENFORCE_TIMEOUT_MS = 3000;
// The tools that change a file, and the name the Claude Code hook knows each by (what `klatch hook --event PreToolUse` reads).
const EDIT_TOOLS: Record<string, string> = { edit: "Edit", write: "Write" };
const MAX_REASON_BYTES = 600;
const MAX_OWED_BYTES = 1000;
// `klatch init --harness pi|omp --enforce` writes `true` here; this one line is all it changes.
const ENFORCE_BY_DEFAULT = false;
// `klatch init --harness pi|omp --machine-status` writes `true` here, the same way.
const ACTIVITY_BY_DEFAULT = false;
// Records waiting on a slow klatch are dropped past this many, so they cannot pile up.
const MAX_PENDING_RECORDS = 32;
const MAX_CONVENTION_BYTES = 8192;
// The same byte budgets as the Claude Code hook (#3078): the digest of one call, and of one whole session.
const MAIL_CALL_BYTES = 4000;
const MAIL_SESSION_BYTES = 48000;
const MAIL_TYPE = "klatch-mail";
const CLAIMS_TYPE = "klatch-claims";
const WAKE_TYPE = "klatch-wake";
// The most turns mail may start without a prompt from a person (#3078); after that it waits for the next prompt.
const MAX_WAKES = 3;
// Run detached at shutdown: `hook --event SessionEnd` frees every claim of the member, marks it done in each room and ends its
// credential, and `--checkpoint` writes the final checkpoint. omp gives a shutdown handler 2 seconds, so the handler only
// starts this and returns; if the process is cut off, the claim lease is the backstop.
const SESSION_END_ARGS = ["hook", "--no-join", "--checkpoint", "--event", "SessionEnd"];

function run(bin: string, args: string[], input?: string): string {
  return execFileSync(bin, args, {
    encoding: "utf8",
    timeout: CALL_TIMEOUT_MS,
    input,
    stdio: [input === undefined ? "ignore" : "pipe", "pipe", "ignore"],
    env: process.env,
  });
}

function cut(text: string, limit: number): string {
  const bytes = Buffer.from(text);
  return bytes.length <= limit ? text : Buffer.from(bytes.subarray(0, limit)).toString() + "\n[digest cut]";
}

export default function klatch(pi: any): void {
  const name = process.env.KLATCH_NAME;
  if (!name) return; // inert without a member name
  const bin = process.env.KLATCH_BIN || "klatch";
  const room = process.env.KLATCH_ROOM || "lobby";
  const task = (process.env.KLATCH_TASK || "").split("\n")[0].trim();
  let convention = "";
  let warned = false;
  let mailBytes = 0;

  // The unread messages for this member, as `klatch hook` prints them for a prompt: it marks them read, keeps the
  // priority order, labels them as data and applies its own budgets; the caps here are a second guard. Empty on any failure.
  const mail = (): string => {
    if (mailBytes >= MAIL_SESSION_BYTES) return "";
    try {
      const text = run(bin, ["hook", "--no-join"], '{"hook_event_name":"UserPromptSubmit"}').trim();
      if (!text) return "";
      const room = Math.min(MAIL_CALL_BYTES, MAIL_SESSION_BYTES - mailBytes);
      const out = cut(text, room);
      mailBytes += Buffer.byteLength(out);
      return out;
    } catch {
      return "";
    }
  };

  const warn = (why: string) => {
    if (warned) return;
    warned = true;
    try {
      console.error("klatch: not available, continuing without it (" + why + ")");
    } catch {}
  };

  // Once per session (#3185): hand klatch the harness's own session id and process id, so that a claim of this session
  // lapses soon after the harness ends. Neither is trusted: klatch records the pid only when it is a process above the
  // call, and refuses a session id another member holds. Best effort; a failure is one line and changes nothing else.
  const bindSession = (ctx: any): void => {
    try {
      const id = ctx && ctx.sessionManager && ctx.sessionManager.getSessionId && ctx.sessionManager.getSessionId();
      if (typeof id !== "string" || !/^[A-Za-z0-9._-]{1,80}$/.test(id)) return;
      run(bin, ["session", "bind", "--session-id", id, "--harness-pid", String(process.pid)]);
    } catch (e: any) {
      warn(e && e.code ? String(e.code) : "klatch session bind failed");
    }
  };

  // Activity records (#3080) run one after another, so klatch times them in the order they happened, and no handler for a
  // tool call waits for one.
  const activity = (process.env.KLATCH_MACHINE_STATUS ?? (ACTIVITY_BY_DEFAULT ? "1" : "0")) === "1";
  let records: Promise<void> = Promise.resolve();
  let pending = 0;
  let inTurn = false;
  const record = (event: string): void => {
    if (!activity || pending >= MAX_PENDING_RECORDS) return;
    pending += 1;
    records = records.then(
      () =>
        new Promise<void>((resolve) => {
          const done = () => {
            pending -= 1;
            resolve();
          };
          try {
            const args = ["hook", "--no-join", "--record-only", "--machine-status", "--event", event];
            const child = spawn(bin, args, { stdio: "ignore", timeout: CALL_TIMEOUT_MS, env: process.env });
            child.once("error", done);
            child.once("exit", done);
          } catch {
            done();
          }
        }),
    );
  };

  // A room with an open goal (its board has a `goals:` section) also gets the team block (#3056), as the Claude Code
  // session start adds it. Empty on any failure, so the convention itself is never lost to it.
  const teamBlock = (): string => {
    try {
      if (!/^goals:$/m.test(run(bin, ["board", room]))) return "";
      const text = run(bin, ["convention", "--team", "--room", room]).trim();
      return Buffer.byteLength(text) <= MAX_CONVENTION_BYTES ? "\n\n" + text : "";
    } catch {
      return "";
    }
  };

  // Messages at the start mean a resumed session (#3345): omp gives no reason, and `pi -c` says "startup".
  const hasPast = (ctx: any): boolean => {
    try {
      return ctx.sessionManager.getEntries().some((e: any) => e && e.type === "message");
    } catch {
      return false;
    }
  };

  // Waking an idle session (#3078): while nothing runs, `klatch wake --addressed` watches for mail addressed to this member
  // (a DM, a mention, an ask to it) and exits 2 with a pointer without content; that starts a turn. klatch marks what it
  // pointed at, so the same message never wakes twice, and at most MAX_WAKES turns start without a prompt from a person.
  // Only with a UI: a one-shot run or a subagent has no idle session to wake.
  let watcher: any;
  let wakes = 0;
  // set by a quit: a turn end or compaction the harness still fires then asks klatch nothing and starts no watcher
  let closed = false;
  const unwatch = (): void => {
    const child = watcher;
    watcher = undefined;
    try {
      if (child) child.kill();
    } catch {}
  };
  const watch = (ctx: any): void => {
    unwatch();
    if (!ctx || !ctx.hasUI || wakes >= MAX_WAKES) return;
    try {
      const child = spawn(bin, ["wake", "--addressed"], { stdio: ["ignore", "ignore", "pipe"], env: process.env });
      watcher = child;
      let said = "";
      child.stderr.on("data", (d: any) => {
        if (said.length < MAIL_CALL_BYTES) said += String(d);
      });
      child.on("error", () => {});
      child.once("close", (code: number | null) => {
        if (watcher !== child) return;
        watcher = undefined;
        // an older klatch refuses the flag with exit 2 as well, so only its pointer counts
        const at = said.indexOf("[klatch]");
        if (code !== 2 || at < 0) return;
        wakes += 1;
        try {
          const content = cut(said.slice(at).trim(), MAIL_CALL_BYTES);
          pi.sendMessage({ customType: WAKE_TYPE, content, display: true }, { triggerTurn: true, deliverAs: "followUp" });
        } catch {}
      });
      // the watcher never holds the harness open; it ends by itself when the harness is gone
      child.unref();
      child.stderr.unref?.();
    } catch {}
  };
  pi.on("input", async (event: any) => {
    if (event && event.source === "interactive") wakes = 0;
  });

  pi.on("session_start", async (event: any, ctx: any) => {
    closed = false;
    try {
      run(bin, ["join", room]);
      bindSession(ctx);
      const text = run(bin, ["convention", "--name", name, "--room", room]);
      convention = Buffer.byteLength(text) <= MAX_CONVENTION_BYTES ? text.trim() : "";
      if (!convention) warn("the convention text is over its size cap");
      else convention += teamBlock();
      const fresh = !event || event.reason === undefined || event.reason === "startup" || event.reason === "new";
      if (task && fresh && !hasPast(ctx)) run(bin, ["post", room, "working: " + task]);
      watch(ctx);
    } catch (e: any) {
      warn(e && e.code ? String(e.code) : "klatch failed");
    }
  });

  // Runs before every prompt, so it must be idempotent.
  pi.on("before_agent_start", async (event: any) => {
    const result: any = {};
    inTurn = true;
    unwatch();
    record("UserPromptSubmit");
    try {
      if (convention) {
        if (Array.isArray(event.systemPrompt)) {
          // omp: the system prompt is a list of parts; append ours once, never replace the list.
          if (!event.systemPrompt.some((p: any) => typeof p === "string" && p.includes(MARKER))) {
            result.systemPrompt = [...event.systemPrompt, convention];
          }
        } else {
          // Pi: a named section of the structured options; setting it again changes nothing.
          const opts = event.systemPromptOptions;
          if (opts && typeof opts === "object") {
            opts.sections = opts.sections && typeof opts.sections === "object" ? opts.sections : {};
            opts.sections.klatch = convention;
          }
        }
      }
      const text = mail();
      if (text) result.message = { customType: MAIL_TYPE, content: text, display: false };
    } catch {}
    return Object.keys(result).length ? result : undefined;
  });

  // The claims this member holds, one per line, from `klatch claims`. Empty on any failure.
  const ownClaims = (): string[] => {
    try {
      return run(bin, ["claims", room])
        .split("\n")
        .map((l) => l.split("\t"))
        .filter((f) => f[1] === name && f[0])
        .map((f) => f[0] + (f[2] ? " (" + f[2].trim() + ")" : ""));
    } catch {
      return [];
    }
  };

  // After a compaction the model has forgotten what it claimed: write the machine checkpoint and tell it once.
  const afterCompaction = async () => {
    if (closed) return;
    try {
      await records;
      // `--event Stop` is what makes this the checkpoint; without it `hook` prints the digest and marks the mail read,
      // and nobody shows it to the model (found against a real binary, #3093).
      run(bin, ["hook", "--no-join", "--checkpoint", "--event", "Stop"], "{}");
      // that Stop is not the end of this turn: say so, or the rest of it would not be counted
      if (inTurn) record("UserPromptSubmit");
      record("Compaction"); // counted for `klatch stats --me` (#3071)
      const held = ownClaims();
      if (held.length) {
        const text = "klatch: you still hold these claims in room " + room + ": " + held.join(", ") + ". Release each when you finish with it.";
        pi.sendMessage({ customType: CLAIMS_TYPE, content: cut(text, MAIL_CALL_BYTES), display: false }, { deliverAs: "steer" });
      }
    } catch {}
  };
  pi.on("session_compact", afterCompaction);

  // At the end of the session release the claims and write the final checkpoint, without waiting for either. Pi tells a quit
  // from a reload, a new session, a resume or a fork (the member lives on in those); omp's event carries no reason.
  pi.on("session_shutdown", async (event: any) => {
    try {
      const reason = event && event.reason;
      unwatch();
      if (reason !== undefined && reason !== "quit") return;
      closed = true;
      const child = spawn(bin, SESSION_END_ARGS, { detached: true, stdio: ["pipe", "ignore", "ignore"], env: process.env });
      child.stdin.on("error", () => {});
      child.stdin.end("{}");
      child.on("error", () => {});
      child.unref();
    } catch {}
  });

  // Opt-in claim enforcement (#3194). Registered only when it is on, so a member that did not ask for it keeps omp's
  // speculative launch and pays nothing. Before an `edit` or `write` it asks klatch the same question the Claude Code pre-edit
  // hook asks; klatch exits 2 with the reason (it names the holder) when another member holds the path. Every other outcome
  // (klatch down, slow, failing, no path) lets the edit through: this guard never stops the harness.
  if ((process.env.KLATCH_ENFORCE ?? (ENFORCE_BY_DEFAULT ? "1" : "0")) === "1") {
    pi.on("tool_call", async (event: any, ctx: any) => {
      try {
        const tool = event && EDIT_TOOLS[event.toolName];
        const path = event && event.input && event.input.path;
        if (!tool || typeof path !== "string" || !path) return undefined;
        const input = JSON.stringify({
          hook_event_name: "PreToolUse",
          tool_name: tool,
          tool_input: { file_path: path },
          cwd: (ctx && typeof ctx.cwd === "string" && ctx.cwd) || process.cwd(),
        });
        const r = spawnSync(bin, ["hook", "--no-join", "--event", "PreToolUse"], {
          encoding: "utf8",
          timeout: ENFORCE_TIMEOUT_MS,
          input,
          stdio: ["pipe", "pipe", "pipe"],
          env: process.env,
        });
        if (r.error || r.status !== 2) return undefined;
        const reason = cut(String(r.stderr || "").trim(), MAX_REASON_BYTES);
        return { block: true, reason: reason || "klatch: another member holds this path" };
      } catch {
        return undefined;
      }
    });
  }

  if (activity) {
    pi.on("tool_result", async () => {
      if (!closed) record("PostToolUse");
    });
  }

  // The pre-finish print (#3059, #3078): what this member still owes, in at most four lines of numbers, for the person at
  // the screen only. Nothing goes to the model, so it cannot start another turn. Without a UI (a one-shot run, a
  // subagent) klatch is not asked.
  const showOwed = (ctx: any): void => {
    try {
      if (!ctx || !ctx.hasUI || !ctx.ui || typeof ctx.ui.notify !== "function") return;
      const text = run(bin, ["hook", "--no-join", "--owed", "--event", "Stop"]).trim();
      if (text) ctx.ui.notify(cut(text, MAX_OWED_BYTES), "info");
    } catch {}
  };

  // The end of the run of one prompt. Waiting here delays no tool call, and lets the record out before a one-shot run ends.
  pi.on("agent_end", async (_event: any, ctx: any) => {
    inTurn = false;
    if (closed) return;
    record("Stop");
    showOwed(ctx);
    watch(ctx);
    await records;
  });

  // Mail that arrives while the agent works reaches it before its next model call: after a turn that ran tools (so the run
  // goes on), the digest is queued as a steering message. After the last turn nothing is queued (that would start another
  // model call); the next prompt picks the mail up above.
  pi.on("turn_end", async (event: any) => {
    if (closed) return;
    try {
      if (!Array.isArray(event && event.toolResults) || event.toolResults.length === 0) return;
      const text = mail();
      if (text) pi.sendMessage({ customType: MAIL_TYPE, content: text, display: false }, { deliverAs: "steer" });
    } catch {}
  });
}
