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
import { execFileSync, spawn } from "node:child_process";

const MARKER = "[klatch convention";
const CALL_TIMEOUT_MS = 5000;
const MAX_CONVENTION_BYTES = 8192;
// The same byte budgets as the Claude Code hook (#3078): the digest of one call, and of one whole session.
const MAIL_CALL_BYTES = 4000;
const MAIL_SESSION_BYTES = 48000;
const MAIL_TYPE = "klatch-mail";
const CLAIMS_TYPE = "klatch-claims";
// Run detached at shutdown: release this member's claims, then write the SessionEnd checkpoint. omp gives a shutdown handler
// 2 seconds, so the handler only starts this and returns; if the process is cut off, the claim lease is the backstop.
const RELEASE_SCRIPT =
  '"$KLATCH_BIN" claims "$KLATCH_ROOM" | awk -F"\\t" -v me="$KLATCH_NAME" \'$2==me{print $1}\' | ' +
  'while IFS= read -r p; do "$KLATCH_BIN" release "$KLATCH_ROOM" "$p" --note "session ended"; done; ' +
  'echo \'{"hook_event_name":"SessionEnd"}\' | "$KLATCH_BIN" hook --no-join --checkpoint >/dev/null';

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

  pi.on("session_start", async (event: any) => {
    try {
      run(bin, ["join", room]);
      const text = run(bin, ["convention", "--name", name, "--room", room]);
      convention = Buffer.byteLength(text) <= MAX_CONVENTION_BYTES ? text.trim() : "";
      if (!convention) warn("the convention text is over its size cap");
      const fresh = !event || event.reason === undefined || event.reason === "startup" || event.reason === "new";
      if (task && fresh) run(bin, ["post", room, "working: " + task]);
    } catch (e: any) {
      warn(e && e.code ? String(e.code) : "klatch failed");
    }
  });

  // Runs before every prompt, so it must be idempotent.
  pi.on("before_agent_start", async (event: any) => {
    const result: any = {};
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
    try {
      run(bin, ["hook", "--no-join", "--checkpoint"], '{"hook_event_name":"Stop"}');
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
      if (reason !== undefined && reason !== "quit") return;
      const child = spawn("sh", ["-c", RELEASE_SCRIPT], {
        detached: true,
        stdio: "ignore",
        env: { ...process.env, KLATCH_BIN: bin, KLATCH_ROOM: room, KLATCH_NAME: name },
      });
      child.on("error", () => {});
      child.unref();
    } catch {}
  });

  // Mail that arrives while the agent works reaches it before its next model call: after a turn that ran tools (so the run
  // goes on), the digest is queued as a steering message. After the last turn nothing is queued (that would start another
  // model call); the next prompt picks the mail up above.
  pi.on("turn_end", async (event: any) => {
    try {
      if (!Array.isArray(event && event.toolResults) || event.toolResults.length === 0) return;
      const text = mail();
      if (text) pi.sendMessage({ customType: MAIL_TYPE, content: text, display: false }, { deliverAs: "steer" });
    } catch {}
  });
}
