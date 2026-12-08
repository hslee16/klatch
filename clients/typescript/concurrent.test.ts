// Calls that wait on one client at the same time each get what is theirs (#2410). Run from this directory:
// node --experimental-strip-types --test concurrent.test.ts (http.test.ts imports this file, so CI runs it).
//
// An in-process server on a Unix socket speaks the wire of the daemon and answers when the test says, so the order of
// answers, messages and refusals is the test's choice. One case runs against the real binary over stdio. Every wait has
// a deadline well under the client's 30 seconds, so a lost response fails an assertion instead of hanging the suite.
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { createServer, type Server, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { afterEach, beforeEach, describe, it } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { ApiError, Client, ProtocolError } from "./klatch.ts";

const here = dirname(fileURLToPath(import.meta.url));
const BIN = process.env.KLATCH_BIN || resolve(here, "../../proto/target/debug/klatch");
const WAIT = 2_000;

type Frame = Record<string, unknown>;
const line = (frame: Frame) => JSON.stringify({ v: 1, ...frame }) + "\n";
const ok = (id: string, result: Frame = {}) => ({ type: "response", id, ok: true, result });
const message = (seq: number, room = "r") => ({ type: "message", room, seq, body: `m${seq}` });

/** A fake daemon that keeps each request until the test answers it. */
class ScriptedDaemon {
  dir = mkdtempSync(join(tmpdir(), "kc-"));
  path = join(this.dir, "d.sock");
  requests: any[] = [];
  private conn: Socket | null = null;
  private srv: Server = createServer((conn) => this.session(conn));

  async listen() {
    await new Promise<void>((r) => this.srv.listen(this.path, r));
  }

  private session(conn: Socket) {
    this.conn = conn;
    conn.on("error", () => {});
    conn.write(line({ type: "hello", member: "m-1", attribution: "typed", clearance: "public" }));
    let buf = "";
    conn.setEncoding("utf8");
    conn.on("data", (chunk: string) => {
      buf += chunk;
      for (let i = buf.indexOf("\n"); i >= 0; i = buf.indexOf("\n")) {
        this.requests.push(JSON.parse(buf.slice(0, i)));
        buf = buf.slice(i + 1);
      }
    });
    conn.on("end", () => conn.end());
  }

  /** The requests received, once there are `n` of them. */
  async received(n: number): Promise<any[]> {
    for (const end = Date.now() + WAIT; this.requests.length < n; await sleep(5)) {
      if (Date.now() > end) throw new Error(`only ${this.requests.length} of ${n} requests arrived`);
    }
    return this.requests;
  }

  /** Send the frames in one write, so the client reads them together. */
  say(...frames: Frame[]) {
    this.conn?.write(frames.map(line).join(""));
  }

  async stop() {
    this.conn?.destroy();
    await new Promise<void>((r) => this.srv.close(() => r()));
    rmSync(this.dir, { recursive: true, force: true });
  }
}

describe("calls in flight at the same time on one client", () => {
  let d: ScriptedDaemon;
  let c: Client;
  beforeEach(async () => {
    d = new ScriptedDaemon();
    await d.listen();
    c = await Client.connectSocket(d.path);
    c.requestTimeoutMs = WAIT;
  });
  afterEach(async () => {
    await c.close();
    await d.stop();
  });

  it("a post answers while nextMessage waits, and nextMessage still gets the next message", async () => {
    const waiting = c.nextMessage(WAIT);
    const posted = c.post("r", "hi");
    const [f] = await d.received(1);
    d.say(ok(f.id, { seq: 1, id: "x" }));
    assert.deepEqual(await posted, { seq: 1, id: "x" });
    d.say(message(2));
    assert.equal((await waiting)?.seq, 2);
  });

  it("a request answers while collect waits for caught_up", async () => {
    const subscribed = c.subscribe("r", 0);
    const [sub] = await d.received(1);
    d.say(ok(sub.id, { head: 1 }));
    await subscribed;
    const collecting = c.collect(true, WAIT);
    const asked = c.request("x");
    const requests = await d.received(2);
    d.say(ok(requests[1].id, { n: 1 }));
    assert.deepEqual(await asked, { n: 1 });
    d.say(message(1), { type: "caught_up", room: "r", head: 1 });
    const got = await collecting;
    assert.deepEqual(got.messages.map((m) => m.seq), [1]);
    assert.equal(got.caughtUp?.room, "r");
  });

  it("two reads each get their own answer, with a message between and the answers in either order", async () => {
    for (const order of [[0, 1], [1, 0]]) {
      d.requests = [];
      const both = Promise.all([c.read("a"), c.read("b")]);
      const requests = await d.received(2);
      const answer = (i: number) => ok(requests[i].id, { messages: [requests[i].params.room] });
      d.say(message(order[0] + 1), answer(order[0]), message(10), answer(order[1]));
      assert.deepEqual(await both, [["a"], ["b"]], String(order));
      await c.collect();
    }
  });

  it("a policy refusal goes with the request it names, not with another one in flight", async () => {
    const first = c.request("one");
    const second = c.request("two").then(
      () => assert.fail("two was refused"),
      (e: ApiError) => e,
    );
    const [one, two] = await d.received(2);
    d.say({ type: "refusal", request: two.id, rule: "label", reason: "too high" });
    d.say({ type: "response", id: two.id, ok: false, error: { code: "refused", message: "no" } });
    d.say(ok(one.id, { n: 1 }));
    assert.deepEqual(await first, { n: 1 });
    assert.deepEqual((await second).refusals.map((r) => r.rule), ["label"]);
  });

  it("a refusal of a line fails the oldest request in flight only: the gateway answers in the order it reads", async () => {
    const first = c.request("one").then(
      () => assert.fail("one was not readable"),
      (e: ApiError) => e,
    );
    const second = c.request("two");
    const [, two] = await d.received(2);
    d.say({ type: "refusal", rule: "protocol.decode", reason: "unreadable" }, ok(two.id, { n: 2 }));
    const e = await first;
    assert.ok(e instanceof ApiError, String(e));
    assert.equal(e.code, "protocol.decode");
    assert.deepEqual(await second, { n: 2 });
  });

  it("a request that is never answered fails alone", async () => {
    c.requestTimeoutMs = 300;
    const silent = assert.rejects(c.request("silent"), ProtocolError);
    c.requestTimeoutMs = WAIT;
    const answered = c.request("answered");
    const [, second] = await d.received(2);
    await silent;
    d.say(ok(second.id, { n: 2 }));
    assert.deepEqual(await answered, { n: 2 });
  });

  it("every call in flight fails when the session ends", async () => {
    const calls = [c.request("one"), c.request("two"), c.nextMessage(WAIT)].map((p) => assert.rejects(p, ProtocolError));
    await d.received(2);
    await d.stop();
    await Promise.all(calls);
  });

  it("what follows the answer to a subscribe in the same read belongs to the new stream", async () => {
    const subscribed = c.subscribe("r", 0);
    const [sub] = await d.received(1);
    d.say(ok(sub.id, { head: 1 }), message(1), { type: "caught_up", room: "r", head: 1 });
    await subscribed;
    const got = await c.collect(true, WAIT);
    assert.deepEqual(got.messages.map((m) => m.seq), [1]);
    assert.equal(got.caughtUp?.room, "r");
  });

  it("a refusal that arrived while nothing waited is in `refusals` after the next request", async () => {
    d.say({ type: "refusal", rule: "stream.backend", reason: "gone" });
    await sleep(100);
    const asked = c.request("x");
    const [f] = await d.received(1);
    d.say(ok(f.id));
    await asked;
    assert.deepEqual(c.refusals.map((r) => r.rule), ["stream.backend"]);
  });
});

describe("calls in flight at the same time over stdio", { skip: !existsSync(BIN) }, () => {
  it("posts and reads answer while another call waits for the room's messages", async () => {
    const home = mkdtempSync(join(tmpdir(), "klatch-concurrent-ts-"));
    const env = { PATH: "/usr/bin:/bin", HOME: home, KLATCH_HOME: home, KLATCH_KEY_DIR: join(home, "keys") };
    const alice = await Client.connect(BIN, { ...env, KLATCH_NAME: "alice" });
    const bob = await Client.connect(BIN, { ...env, KLATCH_NAME: "bob" });
    try {
      for (const c of [alice, bob]) {
        c.requestTimeoutMs = 10_000;
        await c.join("r");
      }
      await alice.subscribe("r", 0);
      await alice.collect(true);
      const waiting = alice.nextMessage(20_000);
      const [posted, members, claims] = await Promise.all([alice.post("r", "from alice"), alice.who("r"), alice.claims("r")]);
      assert.ok(posted.seq > 0);
      assert.ok(members.length >= 2);
      assert.deepEqual(claims, []);
      await bob.post("r", "from bob");
      const got = [(await waiting)?.body];
      if (got[0] === "from alice") got.push((await alice.nextMessage(10_000))?.body);
      assert.equal(got.at(-1), "from bob");
    } finally {
      await alice.close();
      await bob.close();
      rmSync(home, { recursive: true, force: true });
    }
  });
});
