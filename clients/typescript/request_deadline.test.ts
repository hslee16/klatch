// A request ends when the gateway refuses its line, and never waits past its deadline (#1877). Run from this directory:
// node --experimental-strip-types --test request_deadline.test.ts (http.test.ts imports this file, so CI runs it).
//
// The gateway answers a line it cannot read (a lone surrogate, which JSON.stringify escapes but the gateway cannot
// decode, or a line over MAX_LINE_BYTES) with a `refusal` that has no `request` (rule `protocol.decode`) and never with a
// `response`; its heartbeats then keep the session busy. NaN and Infinity are not planted lines here: JSON.stringify
// writes them as `null`, so the gateway reads the line and answers it. Every call races its own limit, so a client that
// hangs fails an assertion instead of hanging the suite.
import assert from "node:assert/strict";
import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { existsSync, mkdtempSync, openSync, readFileSync, rmSync } from "node:fs";
import { createServer, type Server, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { afterEach, describe, it } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import * as klatch from "./klatch.ts";
import { ApiError, Client, ProtocolError } from "./klatch.ts";

const here = dirname(fileURLToPath(import.meta.url));
const BIN = process.env.KLATCH_BIN || resolve(here, "../../proto/target/debug/klatch");
const SERVER_BIN = process.env.KLATCH_SERVER_BIN || resolve(here, "../../proto/target/debug/klatch-server");
const ISSUE_BIN = process.env.KLATCH_ISSUE_BIN || resolve(here, "../../proto/target/debug/examples/issue_test_credential");
const LIMIT_MS = 8_000; // what a call gets before the test calls it a hang; well under the gateway's 15 s heartbeat
const HUNG = "hung";

type Outcome = { kind: "ok" | "raised" | typeof HUNG; value: any };

/** What `call()` did within `limitMs`: it answered, it threw, or it hung. */
async function outcome(call: () => Promise<unknown>, limitMs = LIMIT_MS): Promise<Outcome> {
  let timer: NodeJS.Timeout | undefined;
  const hung = new Promise<Outcome>((r) => {
    timer = setTimeout(() => r({ kind: HUNG, value: null }), limitMs);
  });
  const done = call().then(
    (value): Outcome => ({ kind: "ok", value }),
    (value): Outcome => ({ kind: "raised", value }),
  );
  const result = await Promise.race([done, hung]);
  clearTimeout(timer);
  return result;
}

/** A throwaway store reached over stdio, the daemon's socket, or `klatch-server http`. */
class Store {
  home = mkdtempSync(join(tmpdir(), "klatch-deadline-ts-"));
  sockdir = mkdtempSync(join("/tmp", "kc-")); // a socket path is limited to about 100 bytes
  clients: Client[] = [];
  private server: ChildProcess | null = null;
  readonly transport: "stdio" | "daemon" | "http";
  constructor(transport: "stdio" | "daemon" | "http") {
    this.transport = transport;
  }
  private env() {
    return { PATH: "/usr/bin:/bin", HOME: this.home, KLATCH_HOME: this.home, KLATCH_KEY_DIR: join(this.home, "keys") };
  }
  /** Start the server and wait for its listening line; what follows the pattern's group, or "". */
  private async listen(args: string[], pattern: RegExp): Promise<string> {
    const log = join(this.sockdir, "err.log");
    this.server = spawn(SERVER_BIN, args, { env: this.env(), stdio: ["ignore", "ignore", openSync(log, "w")] });
    for (let i = 0; i < 3000; i++) {
      const m = pattern.exec(readFileSync(log, "utf8"));
      if (m) return m[1] ?? "";
      await sleep(20);
    }
    throw new Error("the server never listened");
  }
  async client(name: string): Promise<Client> {
    const c = await this.connect(name);
    this.clients.push(c);
    return c;
  }
  private async connect(name: string): Promise<Client> {
    if (this.transport === "stdio") return Client.connect(BIN, { ...this.env(), KLATCH_NAME: name });
    if (this.transport === "daemon") {
      const sock = join(this.sockdir, "d.sock");
      await this.listen(["daemon", "--socket", sock], /(daemon listening on)/);
      return Client.connectSocket(sock, { name });
    }
    const port = await this.listen(["http", "--listen", "127.0.0.1:0"], /http listening on 127\.0\.0\.1:(\d+) [^\n]*\n/);
    const out = spawnSync(ISSUE_BIN, [name], { env: this.env(), encoding: "utf8", timeout: 60000 });
    if (out.status !== 0) throw new Error("the credential helper failed: " + out.stderr.trim());
    return Client.connectHttp(`http://127.0.0.1:${port}`, { member: name, token: out.stdout.trim(), connectTimeoutMs: 10000 });
  }
  async close() {
    for (const c of this.clients) await c.close();
    this.server?.kill("SIGKILL");
    rmSync(this.sockdir, { recursive: true, force: true });
    rmSync(this.home, { recursive: true, force: true });
  }
}

// What each planted call sends, and a piece of its text the error must never repeat.
const PLANTED: Record<string, [(c: Client) => Promise<unknown>, string]> = {
  "lone surrogate": [(c) => c.post("r", "secret\ud800text"), "secret"],
  "over the line limit": [(c) => c.post("r", "secret" + "é".repeat(600_000)), "secret"],
};

function assertRefused(name: string, o: Outcome, c: Client, secret: string) {
  assert.notEqual(o.kind, HUNG, `${name}: the request never ended`);
  assert.equal(o.kind, "raised", name);
  assert.ok(o.value instanceof ApiError, `${name}: ${o.value}`);
  assert.equal(o.value.code, "protocol.decode", name);
  assert.match(o.value.detail, /will not answer/, name);
  assert.ok(!String(o.value).includes(secret), name);
  assert.ok(!JSON.stringify(o.value.refusals).includes(secret), name);
  assert.deepEqual(o.value.refusals.map((r: any) => r.rule), ["protocol.decode"], name);
  assert.deepEqual(c.refusals, o.value.refusals, name);
}

// What each transport needs built, as conformance.test.ts guards it: CI's client job builds klatch but not klatch-server,
// so the daemon and HTTP cases skip there, and the heartbeat fake below runs everywhere with no binary.
const NEEDS = { stdio: [BIN], daemon: [SERVER_BIN], http: [SERVER_BIN, ISSUE_BIN] };
for (const transport of ["stdio", "daemon", "http"] as const) {
  const skip = !NEEDS[transport].every((p) => existsSync(p));
  describe(`a refused request line over ${transport}`, { skip }, () => {
    let s: Store;
    afterEach(async () => s.close());

    // Over HTTP a body over the limit is answered 413 before the session sees it: a ProtocolError, as before.
    const planted = transport === "http" ? ["lone surrogate"] : Object.keys(PLANTED);
    for (const name of planted) {
      it(`${name} is refused at once and the session carries on`, async () => {
        s = new Store(transport);
        const c = await s.client("alice");
        const [call, secret] = PLANTED[name];
        const started = Date.now();
        assertRefused(name, await outcome(() => call(c)), c, secret);
        assert.ok(Date.now() - started < 5_000, name);
        const after = await outcome(() => c.post("r", "after"));
        assert.equal(after.kind, "ok", String(after.value));
        assert.deepEqual(c.refusals, []);
      });
    }

    it("NaN and Infinity are sent as null, so the gateway answers them", async () => {
      s = new Store(transport);
      const c = await s.client("alice");
      for (const bad of [NaN, Infinity, -Infinity]) {
        const o = await outcome(() => c.request("history", { room: "r", limit: bad }));
        assert.notEqual(o.kind, HUNG, String(bad));
      }
    });

    it("an ack the gateway could not read is refused locally and the next request is unaffected", async () => {
      s = new Store(transport);
      const c = await s.client("alice");
      const bads: unknown[] = [NaN, "x", null, -5, 1.5, Infinity, 2 ** 60];
      for (const [i, bad] of bads.entries()) {
        assert.throws(() => c.ack("r", bad as number), TypeError, String(bad));
        const o = await outcome(() => c.post("r", `after ack ${i}`));
        assert.equal(o.kind, "ok", `${String(bad)}: ${o.value}`);
        assert.ok("seq" in o.value);
      }
      assert.throws(() => c.ack("secret\ud800", 1), (e: Error) => e instanceof TypeError && !e.message.includes("secret"));
      assert.throws(() => c.ack("r".repeat(1_100_000), 1), TypeError);
      assert.equal((await outcome(() => c.post("r", "last"))).kind, "ok");
    });

    it("after a valid ack a refused line still ends the request at once", async () => {
      s = new Store(transport);
      const c = await s.client("alice");
      await c.post("r", "one");
      c.ack("r", 1);
      const [call, secret] = PLANTED["lone surrogate"];
      const started = Date.now();
      assertRefused("lone surrogate", await outcome(() => call(c)), c, secret);
      assert.ok(Date.now() - started < 5_000);
      assert.equal((await outcome(() => c.post("r", "two"))).kind, "ok");
    });

    it("a normal request still answers", async () => {
      s = new Store(transport);
      const c = await s.client("alice");
      await c.post("r", "hello");
      const o = await outcome(() => c.history("r"));
      assert.equal(o.kind, "ok", String(o.value));
      assert.deepEqual(o.value.messages.map((m: any) => m.body), ["hello"]);
    });
  });
}

type Answer = (frame: any) => Record<string, unknown>[] | Promise<Record<string, unknown>[]>;
const frameLine = (frame: Record<string, unknown>) => JSON.stringify({ v: 1, ...frame }) + "\n";
const okFrame = (id: string, result: Record<string, unknown>) => ({ type: "response", id, ok: true, result });

/** A fake daemon that sends a heartbeat every 50 ms and answers each request (never an ack) with what `answer` says. */
class HeartbeatDaemon {
  dir = mkdtempSync(join(tmpdir(), "kc-"));
  path = join(this.dir, "d.sock");
  private conns: Socket[] = [];
  private srv: Server;
  private beat: NodeJS.Timeout;
  private answer: Answer;
  seen: any[] = [];
  constructor(answer: Answer) {
    this.answer = answer;
    this.srv = createServer((conn) => this.session(conn));
    this.beat = setInterval(() => this.conns.forEach((c) => c.write(frameLine({ type: "heartbeat" }))), 50);
  }
  async listen() {
    await new Promise<void>((r) => this.srv.listen(this.path, r));
  }
  private session(conn: Socket) {
    this.conns.push(conn);
    conn.on("error", () => {});
    conn.write(frameLine({ type: "hello", member: "m-1", attribution: "typed", clearance: "public" }));
    let buf = "";
    conn.setEncoding("utf8");
    conn.on("data", async (chunk: string) => {
      buf += chunk;
      for (let i = buf.indexOf("\n"); i >= 0; i = buf.indexOf("\n")) {
        const frame = JSON.parse(buf.slice(0, i));
        buf = buf.slice(i + 1);
        this.seen.push(frame);
        if (frame.type !== "request") continue;
        for (const out of await this.answer(frame)) conn.write(frameLine(out));
      }
    });
  }
  async stop() {
    clearInterval(this.beat);
    this.conns.forEach((c) => c.destroy());
    await new Promise<void>((r) => this.srv.close(() => r()));
    rmSync(this.dir, { recursive: true, force: true });
  }
}

describe("a request against nothing but heartbeats", () => {
  let d: HeartbeatDaemon;
  let c: Client;
  afterEach(async () => {
    await c.close();
    await d.stop();
  });
  async function serve(answer: Answer = () => []): Promise<Client> {
    d = new HeartbeatDaemon(answer);
    await d.listen();
    c = await Client.connectSocket(d.path);
    return c;
  }

  it("the default deadline is thirty seconds", async () => {
    await serve();
    assert.equal((klatch as Record<string, unknown>).REQUEST_TIMEOUT_MS, 30_000);
    assert.equal(c.requestTimeoutMs, 30_000);
  });

  it("heartbeats do not extend the deadline", async () => {
    await serve();
    c.requestTimeoutMs = 500;
    const started = Date.now();
    const o = await outcome(() => c.request("history", { room: "r" }));
    const elapsed = Date.now() - started;
    assert.notEqual(o.kind, HUNG, "heartbeats kept the request waiting");
    assert.ok(o.value instanceof ProtocolError, String(o.value));
    assert.match(String(o.value), /did not answer/);
    assert.ok(elapsed >= 450 && elapsed < 3_000, String(elapsed));
  });

  it("the deadline counts from the send, and each request gets its own", async () => {
    await serve();
    c.requestTimeoutMs = 1_500;
    assert.equal((await outcome(() => c.request("x"))).kind, "raised");
    const started = Date.now();
    await outcome(() => c.request("y"));
    assert.ok(Date.now() - started >= 1_400);
  });

  it("an answer that comes after heartbeats but inside the deadline is returned", async () => {
    await serve(async (f) => {
      await sleep(300);
      return [okFrame(f.id, { n: 1 })];
    });
    c.requestTimeoutMs = 2_000;
    assert.deepEqual(await outcome(() => c.request("x")), { kind: "ok", value: { n: 1 } });
  });

  for (const rule of ["protocol.decode", "protocol.version", "frame.too_large"]) {
    it(`a refusal of the line (${rule}) ends the request with its rule`, async () => {
      await serve(() => [{ type: "refusal", rule, reason: "unreadable" }]);
      // the refused text never comes back, with or without a binary to plant it in
      const o = await outcome(() => c.post("r", "secret-body"));
      assert.equal(o.kind, "raised", String(o.value));
      assert.ok(o.value instanceof ApiError, String(o.value));
      assert.equal(o.value.code, rule);
      assert.deepEqual(o.value.refusals.map((r: any) => r.rule), [rule]);
      assert.deepEqual(c.refusals, o.value.refusals);
      assert.match(o.value.detail, /unreadable/);
      assert.ok(!String(o.value).includes("secret"), String(o.value));
    });
  }

  it("a refusal of another rule, or naming a request, does not end the request", async () => {
    await serve((f) => [
      { type: "refusal", rule: "stream.backend", reason: "the room went away" },
      { type: "refusal", request: "c9", rule: "protocol.decode", reason: "not this one" },
      okFrame(f.id, { n: 2 }),
    ]);
    c.requestTimeoutMs = 2_000;
    assert.deepEqual(await outcome(() => c.request("x")), { kind: "ok", value: { n: 2 } });
    assert.equal(c.refusals.length, 2);
  });

  it("an unreadable ack is never sent, so no later refusal is mistaken for it", async () => {
    await serve((f) => [okFrame(f.id, { n: 3 })]);
    c.requestTimeoutMs = 2_000;
    for (const bad of [Number.NaN, "x", -1, 1.5, null]) assert.throws(() => c.ack("r", bad as number), TypeError);
    assert.throws(() => c.ack("\ud800", 1), TypeError);
    assert.deepEqual(await outcome(() => c.request("x")), { kind: "ok", value: { n: 3 } });
    assert.deepEqual(d.seen.map((f) => f.type), ["request"], "nothing but the request was sent");
  });

  it("a valid ack is sent, and a refusal of the next line then ends that request at once", async () => {
    await serve(() => [{ type: "refusal", rule: "protocol.decode", reason: "unreadable" }]);
    c.ack("r", 0);
    c.ack("r", 7);
    c.requestTimeoutMs = 5_000;
    const started = Date.now();
    const o = await outcome(() => c.request("x"));
    assert.ok(o.value instanceof ApiError, String(o.value));
    assert.equal(o.value.code, "protocol.decode");
    assert.ok(Date.now() - started < 2_000);
    assert.deepEqual(d.seen.slice(0, 2).map((f) => [f.type, f.seq]), [["ack", 0], ["ack", 7]]);
  });

  it("a policy refusal still comes with its failed response", async () => {
    await serve((f) => [
      { type: "refusal", request: f.id, rule: "label", reason: "too high" },
      { type: "response", id: f.id, ok: false, error: { code: "refused", message: "no" } },
    ]);
    const o = await outcome(() => c.request("x"));
    assert.ok(o.value instanceof ApiError);
    assert.equal(o.value.code, "refused");
    assert.deepEqual(o.value.refusals.map((r: any) => r.rule), ["label"]);
  });
});
