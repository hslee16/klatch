// Wait for a server the tests started to say it is listening (#1554). The TypeScript twin of clients/python/daemon_wait.py.
//
// The ready signal is a complete line the server prints on stderr once its socket is bound. The wait ends on the line,
// on the server's exit (reported at once, with its exit status and the tail of what it said) or on the deadline (the
// server is killed). The message carries the server's stderr tail only, bounded to TAIL_BYTES; never its environment,
// arguments or credentials.
import { type ChildProcess, spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

// the one guard of every test stand-in and server (#2939)
const ORPHAN_GUARD = fileURLToPath(new URL("../../proto/klatch/tests/common/orphan-guard.sh", import.meta.url));
export const MAX_SERVER_S = 600;

/** Kill -9 `pid` if this process goes away, even by kill -9, or after `maxS` seconds. */
export function guard(pid: number, maxS: number = MAX_SERVER_S): void {
  spawn("/bin/sh", [ORPHAN_GUARD, String(process.pid), String(pid), String(maxS)], { stdio: "ignore", detached: true }).unref();
}

export const DEADLINE_MS = 60000; // an upper bound for a loaded machine, never a pause: a server that is up ends the wait at once
export const TAIL_BYTES = 4000;
const POLL_MS = 20;

function said(log: string): string {
  return readFileSync(log, "utf8");
}

function tail(text: string): string {
  const buf = Buffer.from(text, "utf8");
  if (buf.length <= TAIL_BYTES) return text;
  return "[...truncated...]" + buf.subarray(buf.length - TAIL_BYTES).toString("utf8");
}

/** The match of `pattern` (which must match a whole line, newline included) in what `proc` wrote to the file `log`.
 * Rejects naming `what`, the exit status or the deadline, and the tail of the server's stderr. */
export async function awaitLine(
  proc: ChildProcess,
  log: string,
  pattern: RegExp,
  what: string,
  deadlineMs: number = DEADLINE_MS,
): Promise<RegExpExecArray> {
  if (proc.pid !== undefined) guard(proc.pid);
  const until = Date.now() + deadlineMs;
  for (;;) {
    let text = said(log);
    let m = pattern.exec(text);
    if (m) return m;
    if (proc.exitCode !== null || proc.signalCode !== null) {
      // it may have printed the line just before it exited; one more look settles that
      text = said(log);
      m = pattern.exec(text);
      if (m) return m;
      const how = proc.exitCode !== null ? `status ${proc.exitCode}` : `signal ${proc.signalCode}`;
      throw new Error(`${what} never listened: it exited with ${how}; its stderr was:\n${tail(text)}`);
    }
    if (Date.now() >= until) {
      proc.kill("SIGKILL");
      throw new Error(
        `${what} never listened within ${(deadlineMs / 1000).toFixed(1)} s (it was still running and was killed); its stderr was:\n${tail(text)}`,
      );
    }
    await sleep(POLL_MS);
  }
}
