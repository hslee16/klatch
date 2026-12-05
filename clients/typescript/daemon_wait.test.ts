// The daemon-start helper names its cause when a server does not come up (#1554).
// node --experimental-strip-types --test daemon_wait.test.ts (CI and the gate run it with the other client tests).
// Needs no klatch binary: the stand-in servers are `node -e` one-liners.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, openSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { describe, it } from "node:test";
import { awaitLine, TAIL_BYTES } from "./daemon_wait.ts";

function start(script: string) {
  const dir = mkdtempSync(join(tmpdir(), "kdw-"));
  const log = join(dir, "err.log");
  const proc = spawn(process.execPath, ["-e", script], { stdio: ["ignore", "ignore", openSync(log, "a")] });
  return { proc, log, done: () => rmSync(dir, { recursive: true, force: true }) };
}

describe("awaitLine", () => {
  it("returns the match once the ready line is complete", async () => {
    const s = start("console.error('daemon listening on /x/d.sock'); setTimeout(()=>{}, 5000)");
    try {
      const m = await awaitLine(s.proc, s.log, /daemon listening on (\S+)\n/, "the daemon", 10000);
      assert.equal(m[1], "/x/d.sock");
    } finally {
      s.proc.kill("SIGKILL");
      s.done();
    }
  });

  it("reports a server that exits at once with its exit status and stderr", async () => {
    const s = start("console.error('store is locked by another process'); process.exit(7)");
    try {
      await assert.rejects(awaitLine(s.proc, s.log, /daemon listening on/, "the daemon", 10000), (e: Error) => {
        assert.match(e.message, /the daemon never listened/);
        assert.match(e.message, /exited with status 7/);
        assert.match(e.message, /store is locked by another process/);
        return true;
      });
    } finally {
      s.done();
    }
  });

  it("reports a server that never listens, kills it, and says what it printed", async () => {
    const s = start("console.error('still opening the store'); setTimeout(()=>{}, 60000)");
    try {
      await assert.rejects(awaitLine(s.proc, s.log, /daemon listening on/, "the daemon", 300), (e: Error) => {
        assert.match(e.message, /the daemon never listened within 0\.3 s/);
        assert.match(e.message, /still running and was killed/);
        assert.match(e.message, /still opening the store/);
        return true;
      });
      assert.ok(s.proc.killed || s.proc.signalCode !== null || s.proc.exitCode !== null);
    } finally {
      s.done();
    }
  });

  it("keeps only the tail of a long stderr, bounded in size", async () => {
    const s = start("console.error('HEAD-MARKER'); console.error('x'.repeat(100000)); console.error('TAIL-MARKER'); process.exit(1)");
    try {
      await assert.rejects(awaitLine(s.proc, s.log, /daemon listening on/, "the daemon", 10000), (e: Error) => {
        assert.match(e.message, /TAIL-MARKER/);
        assert.doesNotMatch(e.message, /HEAD-MARKER/);
        assert.ok(e.message.length < TAIL_BYTES + 500, `message is ${e.message.length} bytes`);
        return true;
      });
    } finally {
      s.done();
    }
  });
});
