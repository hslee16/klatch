// Characterisation tests for the socket and stdio paths of the TypeScript client (#1443). Run from this directory:
// node --experimental-strip-types --test socket.test.ts (http.test.ts imports this file, so CI runs it with that one).
//
// They run against a small in-process server on a Unix socket that speaks the wire of the klatch-server daemon (a hello,
// then one answer per request line), and against a tiny fake gateway process for stdio. They pin what the client does
// today: the request framing, how a request skips the frames that are not its answer, what `identify` changes, and what
// `close` does, so the internals can be reorganised without a change in behaviour. The real daemon is exercised by
// conformance.test.ts. Every wait has a deadline.
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type Server, type Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, it } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { ApiError, Client, ProtocolError } from "./klatch.ts";

const HELLO = { type: "hello", member: "m-1", attribution: "typed", clearance: "public" };
type Out = Record<string, unknown> | string;
type Answer = (frame: any) => Out[];

const line = (frame: Record<string, unknown>) => JSON.stringify({ v: 1, ...frame }) + "\n";
const ok = (id: string, result?: Record<string, unknown>) => ({ type: "response", id, ok: true, ...(result === undefined ? {} : { result }) });
const defaultAnswer: Answer = (f) => [ok(f.id, {})];

async function until(cond: () => boolean, ms = 5_000): Promise<void> {
  const end = Date.now() + ms;
  while (!cond()) {
    if (Date.now() > end) throw new Error("the condition never held");
    await sleep(10);
  }
}

class FakeDaemon {
  dir = mkdtempSync(join(tmpdir(), "kc-"));
  path = join(this.dir, "d.sock");
  received: string[] = [];
  ended = false;
  conns: Socket[] = [];
  answer: Answer = defaultAnswer;
  hello: Record<string, unknown> | null = HELLO;
  private srv: Server;

  constructor() {
    this.srv = createServer((conn) => this.session(conn));
  }

  async listen() {
    await new Promise<void>((r) => this.srv.listen(this.path, r));
  }

  private session(conn: Socket) {
    this.conns.push(conn);
    conn.on("error", () => {});
    if (this.hello !== null) conn.write(line(this.hello));
    let buf = "";
    conn.setEncoding("utf8");
    conn.on("data", (chunk: string) => {
      buf += chunk;
      for (let i = buf.indexOf("\n"); i >= 0; i = buf.indexOf("\n")) {
        const text = buf.slice(0, i);
        buf = buf.slice(i + 1);
        this.received.push(text);
        this.answerLine(conn, text);
      }
    });
    conn.on("end", () => {
      this.ended = true;
      conn.end();
    });
  }

  private answerLine(conn: Socket, text: string) {
    const frame = JSON.parse(text);
    if (frame.type !== "request") return;
    for (const out of this.answer(frame)) conn.write(typeof out === "string" ? out : line(out));
  }

  frames(): any[] {
    return this.received.map((l) => JSON.parse(l));
  }

  dropClients() {
    for (const c of this.conns) c.destroy();
  }

  async stop() {
    this.dropClients();
    await new Promise<void>((r) => this.srv.close(() => r()));
    rmSync(this.dir, { recursive: true, force: true });
  }
}

describe("klatch client over the daemon's Unix socket", () => {
  let d: FakeDaemon;
  let clients: Client[];
  beforeEach(async () => {
    d = new FakeDaemon();
    await d.listen();
    clients = [];
  });
  afterEach(async () => {
    for (const c of clients) await c.close();
    await d.stop();
  });

  async function connect(identity: Record<string, string> = {}): Promise<Client> {
    const c = await Client.connectSocket(d.path, identity);
    clients.push(c);
    return c;
  }

  describe("connectSocket", () => {
    it("sends no identify without an identity and takes the hello", async () => {
      const c = await connect();
      assert.deepEqual([c.member, c.attribution, c.clearance], ["m-1", "typed", "public"]);
      assert.deepEqual(d.received, []);
    });

    it("identifies a name first, and the answer replaces member and attribution", async () => {
      d.answer = (f) => [ok(f.id, { member: "alice", attribution: "unattributed" })];
      const c = await connect({ name: "alice" });
      assert.deepEqual([c.member, c.attribution, c.clearance], ["alice", "unattributed", "public"]);
      assert.deepEqual(d.received, ['{"v":1,"type":"request","id":"c1","method":"identify","params":{"name":"alice"}}']);
    });

    it("identifies a member and token as such", async () => {
      d.answer = (f) => [ok(f.id, { member: "w-1", attribution: "verified" })];
      const c = await connect({ member: "w-1", token: "tok" });
      assert.deepEqual([c.member, c.attribution], ["w-1", "verified"]);
      assert.deepEqual(d.frames()[0].params, { member: "w-1", token: "tok" });
    });

    it("keeps the hello values when the answer has no member or attribution", async () => {
      const c = await connect({ name: "alice" });
      assert.deepEqual([c.member, c.attribution], ["m-1", "typed"]);
    });

    it("rejects a bad identity with a TypeError before any connect", async () => {
      const nobody = join(tmpdir(), "kc-no-such.sock");
      const cases: [Record<string, string>, RegExp][] = [
        [{ name: "a", member: "w" }, /not both/],
        [{ name: "a", token: "t" }, /not both/],
        [{ member: "w" }, /a member and a token/],
        [{ token: "t" }, /a member and a token/],
      ];
      for (const [identity, text] of cases) {
        await assert.rejects(Client.connectSocket(nobody, identity), (e: Error) => e instanceof TypeError && text.test(e.message));
      }
    });

    it("rejects with the socket's error for a path nobody listens on", async () => {
      await assert.rejects(Client.connectSocket(join(d.dir, "nobody.sock")), (e: NodeJS.ErrnoException) => e.code === "ENOENT");
    });

    it("rejects a refused identity with an ApiError and closes the socket", async () => {
      d.answer = (f) => [{ type: "response", id: f.id, ok: false, error: { code: "identity.refused", message: "no" } }];
      await assert.rejects(Client.connectSocket(d.path, { name: "mallory" }), (e: ApiError) => e instanceof ApiError && e.code === "identity.refused" && e.detail === "no");
      await until(() => d.ended);
    });

    it("rejects a first frame that is not hello with a ProtocolError", async () => {
      d.hello = { type: "heartbeat" };
      await assert.rejects(Client.connectSocket(d.path), (e: Error) => e instanceof ProtocolError && e.message === "the first frame is hello: got a heartbeat frame");
    });

    it("never repeats a first frame's type when it is not a plain word (#3334)", async () => {
      d.hello = { type: "SECRET words" };
      await assert.rejects(Client.connectSocket(d.path), { message: "the first frame is hello: got a frame of another type" });
    });

    it("rejects with a ProtocolError when the gateway goes before it says hello", async () => {
      d.hello = null;
      setTimeout(() => d.dropClients(), 300);
      await assert.rejects(Client.connectSocket(d.path), (e: Error) => e instanceof ProtocolError && e.message === "the first frame is hello: got the end of the stream");
    });
  });

  describe("request", () => {
    it("frames compact JSON with version, type, id, method, params; ids count up", async () => {
      const c = await connect();
      assert.deepEqual(await c.request("who", { room: "lobby" }), {});
      assert.deepEqual(await c.request("join", { room: "r2" }), {});
      assert.deepEqual(d.received, [
        '{"v":1,"type":"request","id":"c1","method":"who","params":{"room":"lobby"}}',
        '{"v":1,"type":"request","id":"c2","method":"join","params":{"room":"r2"}}',
      ]);
    });

    it("sends empty params when none are given", async () => {
      const c = await connect();
      await c.request("prune");
      assert.equal(d.received[0], '{"v":1,"type":"request","id":"c1","method":"prune","params":{}}');
    });

    it("answers an empty object for a response without a result", async () => {
      d.answer = (f) => [ok(f.id)];
      assert.deepEqual(await (await connect()).request("prune"), {});
    });

    it("returns the result as is", async () => {
      d.answer = (f) => [ok(f.id, { head: 7 })];
      assert.deepEqual(await (await connect()).request("subscribe", { room: "r" }), { head: 7 });
    });

    it("throws an ApiError with code and message for an error response", async () => {
      d.answer = (f) => [{ type: "response", id: f.id, ok: false, error: { code: "refused", message: "rule x" } }];
      const c = await connect();
      await assert.rejects(c.request("post", { room: "r", body: "b" }), (e: ApiError) => {
        assert.deepEqual([e.code, e.detail, e.message, e.refusals], ["refused", "rule x", "refused: rule x", []]);
        return e instanceof ApiError;
      });
    });

    it("uses the code backend for an error response without one", async () => {
      d.answer = (f) => [{ type: "response", id: f.id, ok: false }];
      const c = await connect();
      await assert.rejects(c.request("x"), (e: ApiError) => e.code === "backend" && e.detail === "");
    });

    it("attaches refusal frames that came before the answer, and resets them per request", async () => {
      const refusal = { type: "refusal", rule: "scope", why: "w" };
      d.answer = (f) =>
        f.method === "bad" ? [refusal, { type: "response", id: f.id, ok: false, error: { code: "refused", message: "m" } }] : [ok(f.id, {})];
      const c = await connect();
      await assert.rejects(c.request("bad"), (e: ApiError) => e.refusals.map((r) => r.rule).join() === "scope");
      assert.deepEqual(c.refusals.map((r) => r.rule), ["scope"]);
      await c.request("fine");
      assert.deepEqual(c.refusals, []);
    });

    it("keeps frames that arrive meanwhile and drops the noise", async () => {
      const msg = { type: "message", room: "r", seq: 1, body: "hi" };
      d.answer = (f) => [
        "\n",
        "this is not json\n",
        { type: "heartbeat" },
        { type: "never-heard-of-it", extra: 1 },
        { type: "response", id: "someone-else", ok: true, result: { wrong: true } },
        msg,
        { type: "caught_up", room: "r", head: 1 },
        ok(f.id, { head: 1 }),
      ];
      const c = await connect();
      assert.deepEqual(await c.request("subscribe", { room: "r", from_seq: 0 }), { head: 1 });
      const got = await c.collect();
      assert.deepEqual(got.messages, [{ v: 1, ...msg }]);
      assert.deepEqual(got.caughtUp, { v: 1, type: "caught_up", room: "r", head: 1 });
      assert.deepEqual((await c.collect()).messages, []);
    });

    it("rejects with a ProtocolError when the gateway closes without answering", async () => {
      d.answer = () => [];
      const c = await connect();
      setTimeout(() => d.dropClients(), 300);
      await assert.rejects(c.request("who", { room: "r" }), (e: Error) => e instanceof ProtocolError && /closed the session or did not answer/.test(e.message));
    });

    it("ignores a frame of another protocol version and carries on", async () => {
      d.answer = (f) => ['{"v":2,"type":"message"}\n', ok(f.id, { fine: true })];
      assert.deepEqual(await (await connect()).request("who", { room: "r" }), { fine: true });
    });

    it("rejects with a ProtocolError after close, and sends nothing", async () => {
      const c = await connect();
      await c.close();
      await assert.rejects(c.request("who", { room: "r" }), (e: Error) => e instanceof ProtocolError && e.message === "the session is closed");
      assert.deepEqual(d.received, []);
    });
  });

  describe("methods", () => {
    async function wire(call: (c: Client) => Promise<unknown>, result: Record<string, unknown> = {}): Promise<any> {
      d.answer = (f) => [ok(f.id, result)];
      const c = await connect();
      await call(c);
      return d.frames().at(-1);
    }

    const reviewItem = (over: Record<string, unknown> = {}) => ({ id: 4, room: "vault", seq: 2, to_label: "public", to_room: "open", reason: "crossing", text: "the plan", ...over });

    it("reviewNext returns the item with its target room and label", async () => {
      const item = reviewItem();
      d.answer = (f) => [ok(f.id, { item })];
      const got = await (await connect()).reviewNext();
      assert.equal(d.frames().at(-1).method, "review_next");
      assert.deepEqual(got, item);
      assert.equal(got?.to_room, "open");
      assert.equal(got?.to_label, "public");
    });

    it("reviewNext is null when nothing waits", async () => {
      d.answer = (f) => [ok(f.id, { item: null })];
      assert.equal(await (await connect()).reviewNext(), null);
    });

    it("an item without to_room from an older server reads as an empty one", async () => {
      const { to_room: _gone, ...older } = reviewItem();
      d.answer = (f) => [ok(f.id, { item: older })];
      const got = await (await connect()).reviewNext();
      assert.equal(got?.text, "the plan");
      assert.equal(got?.to_room ?? "", "");
    });

    it("post keeps only the given optionals", async () => {
      let f = await wire((c) => c.post("lobby", "b"));
      assert.deepEqual(f.params, { room: "lobby", body: "b" });
      f = await wire((c) => c.post("lobby", "seeking: x", { label: "L", scope: "s", refs: [{ kind: "pr", value: "1" }] }));
      assert.deepEqual(f.params, { room: "lobby", body: "seeking: x", label: "L", scope: "s", refs: [{ kind: "pr", value: "1" }] });
      f = await wire((c) => c.post("lobby", "b", { label: undefined, kind: "", refs: [] }));
      assert.deepEqual(f.params, { room: "lobby", body: "b", kind: "", refs: [] });
    });

    it("dm, history, claim, release and reviewVerdict leave out what is undefined", async () => {
      assert.deepEqual((await wire((c) => c.dm("bob", "hi"))).params, { to: "bob", body: "hi" });
      assert.deepEqual((await wire((c) => c.dm("bob", "hi", "L"))).params, { to: "bob", body: "hi", label: "L" });
      assert.deepEqual((await wire((c) => c.history("r"), { messages: [] })).params, { room: "r" });
      assert.deepEqual((await wire((c) => c.history("r", { last: 5, since: 2 }), { messages: [] })).params, { room: "r", last: 5, since: 2 });
      assert.deepEqual((await wire((c) => c.claim("r", "a/b"))).params, { room: "r", path: "a/b" });
      assert.deepEqual((await wire((c) => c.claim("r", "a/b", { ttl: 0, reason: "x", shared: false }))).params, { room: "r", path: "a/b", ttl: 0, reason: "x", shared: false });
      assert.deepEqual((await wire((c) => c.release("r", "p"))).params, { room: "r", path: "p" });
      assert.deepEqual((await wire((c) => c.release("r", "p", "n"))).params, { room: "r", path: "p", note: "n" });
      assert.deepEqual((await wire((c) => c.reviewVerdict(3, "deny", { reason: "r" }))).params, { id: 3, verdict: "deny", reason: "r" });
    });

    it("history defaults more, read sends peek, roleAct puts act last", async () => {
      d.answer = (f) => [ok(f.id, { messages: [1] })];
      const c = await connect();
      assert.deepEqual(await c.history("r"), { messages: [1], more: 0 });
      assert.deepEqual(await c.read("r"), [1]);
      assert.deepEqual(d.frames().at(-1).params, { room: "r", peek: false });
      await c.roleAct("close", { room: "r" });
      assert.equal(d.received.at(-1), '{"v":1,"type":"request","id":"c3","method":"role_act","params":{"room":"r","act":"close"}}');
    });

    it("read sends maxMessages and maxBytes as max_messages and max_bytes only when given", async () => {
      assert.deepEqual((await wire((c) => c.read("r"), { messages: [] })).params, { room: "r", peek: false });
      const f = await wire((c) => c.read("r", true, { maxMessages: 3, maxBytes: 2000 }), { messages: [] });
      assert.deepEqual(f.params, { room: "r", peek: true, max_messages: 3, max_bytes: 2000 });
      assert.deepEqual((await wire((c) => c.read("r", false, { maxMessages: 0 }), { messages: [] })).params, { room: "r", peek: false, max_messages: 0 });
      assert.deepEqual((await wire((c) => c.read("r", false, { maxBytes: undefined }), { messages: [] })).params, { room: "r", peek: false });
    });

    it("readBounded answers the messages, omitted and byImportance", async () => {
      d.answer = (f) => [ok(f.id, { messages: [1], omitted: 4, by_importance: true })];
      const c = await connect();
      assert.deepEqual(await c.read("r", false, { maxMessages: 1 }), [1]);
      assert.deepEqual(await c.readBounded("r", false, { maxMessages: 1 }), { messages: [1], omitted: 4, byImportance: true });
      assert.deepEqual(d.frames().at(-1).params, { room: "r", peek: false, max_messages: 1 });
      d.answer = (f) => [ok(f.id, { messages: [1] })];
      assert.deepEqual(await c.readBounded("r", true), { messages: [1], omitted: null, byImportance: false });
      assert.deepEqual(d.frames().at(-1).params, { room: "r", peek: true });
    });

    it("a bound the server refuses is an ApiError and was sent as given", async () => {
      d.answer = (f) => [{ type: "response", id: f.id, ok: false, error: { code: "bad_params", message: "max_messages" } }];
      const c = await connect();
      await assert.rejects(c.read("r", false, { maxMessages: -1 }), (e: Error) => e instanceof ApiError && e.code === "bad_params");
      assert.equal(d.frames().at(-1).params.max_messages, -1);
    });

    it("ack is a frame, not a request, and waits for no answer", async () => {
      const c = await connect();
      c.ack("r", 4);
      await c.request("who", { room: "r" });
      assert.equal(d.received[0], '{"v":1,"type":"ack","room":"r","seq":4}');
    });
  });

  describe("the stream", () => {
    const msg = (seq: number) => ({ type: "message", room: "r", seq, body: String(seq) });

    it("subscribe answers the head and collect waits for caught_up", async () => {
      d.answer = (f) =>
        f.method === "subscribe" ? [ok(f.id, { head: 2 }), msg(1), msg(2), { type: "caught_up", room: "r", head: 2 }] : [ok(f.id, {})];
      const c = await connect();
      assert.equal(await c.subscribe("r"), 2);
      const got = await c.collect(true, 5_000);
      assert.deepEqual(got.messages.map((m) => m.seq), [1, 2]);
      assert.equal((got.caughtUp as any).head, 2);
    });

    it("collect without waiting returns what is there, and null for caughtUp", async () => {
      assert.deepEqual(await (await connect()).collect(), { messages: [], caughtUp: null });
    });

    it("collect until caught up gives up at the deadline", async () => {
      assert.deepEqual(await (await connect()).collect(true, 200), { messages: [], caughtUp: null });
    });

    const caught = (room: string, seq = 0) => ({ type: "caught_up", room, seq });
    const said = (room: string, seq: number) => ({ type: "message", room, seq, body: "x" });

    // The n-th request is answered with `answers[n]` around its `ok`: `before` it, or after it. Each answer is sent from
    // one request, so the order on the wire is fixed.
    async function scripted(...answers: { before?: Out[]; after?: Out[] }[]): Promise<Client> {
      d.answer = (f) => {
        const { before = [], after = [] } = answers.shift()!;
        return [...before, ok(f.id, { head: 0 }), ...after];
      };
      return await connect();
    }

    it("collect waits for a room subscribed after another caught up", async () => {
      const c = await scripted({ after: [caught("a")] }, { after: [said("b", 1), caught("b")] });
      await c.subscribe("a");
      assert.equal((await c.collect(true, 5_000)).caughtUp?.room, "a");
      await c.subscribe("b");
      const got = await c.collect(true, 5_000);
      assert.deepEqual(got.messages.map((m) => m.room), ["b"]);
      assert.equal(got.caughtUp?.room, "b");
    });

    it("collect waits for every room subscribed", async () => {
      const c = await scripted({}, { after: [caught("a"), said("b", 1), caught("b")] });
      await c.subscribe("a");
      await c.subscribe("b");
      const got = await c.collect(true, 5_000);
      assert.deepEqual(got.messages.map((m) => m.room), ["b"]);
      assert.equal(got.caughtUp?.room, "b");
    });

    it("caughtUp is null while a subscribed room is still replaying", async () => {
      const c = await scripted({ after: [caught("a")] }, {});
      await c.subscribe("a");
      await c.collect(true, 5_000);
      await c.subscribe("b");
      assert.equal((await c.collect()).caughtUp, null);
      assert.equal((await c.collect(true, 200)).caughtUp, null);
    });

    it("a mark of the replaced stream does not end the wait after a resubscribe", async () => {
      const c = await scripted({}, { before: [caught("r", 1)], after: [said("r", 2), caught("r", 2)] });
      await c.subscribe("r");
      await c.subscribe("r");
      const got = await c.collect(true, 5_000);
      assert.deepEqual(got.messages.map((m) => m.seq), [2]);
      assert.equal(got.caughtUp?.seq, 2);
    });

    const dropped = (room: string) => ({ type: "refusal", room, rule: "stream.backend", reason: "store failed" });

    it("a stream refusal naming a room ends the wait for it and is reported", async () => {
      const c = await scripted({ after: [caught("a")] }, { after: [dropped("b")] });
      await c.subscribe("a");
      await c.subscribe("b");
      const started = Date.now();
      const got = await c.collect(true, 5_000);
      assert.ok(Date.now() - started < 4_000, "the wait ended with the refusal");
      assert.equal(got.caughtUp, null);
      assert.deepEqual(c.endedRooms(), ["b"]);
      assert.equal(c.refusals.at(-1)?.room, "b");
    });

    it("lastFrameAgeMs grows while silent and resets on a heartbeat", async () => {
      const c = await scripted({ after: [{ type: "heartbeat" }] });
      assert.ok(c.lastFrameAgeMs() < 5_000);
      await new Promise((r) => setTimeout(r, 400));
      assert.ok(c.lastFrameAgeMs() >= 390, "nothing arrived, so the age grew");
      await c.subscribe("a"); // the answer carries a heartbeat after its ok
      await new Promise((r) => setTimeout(r, 100));
      assert.ok(c.lastFrameAgeMs() < 350, "a frame arrived, so the age restarted");
    });

    it("a refusal without a room ends no wait", async () => {
      const c = await scripted({ after: [{ type: "refusal", rule: "stream.backend", reason: "x" }, caught("a")] });
      await c.subscribe("a");
      assert.equal((await c.collect(true, 5_000)).caughtUp?.room, "a");
      assert.deepEqual(c.endedRooms(), []);
    });

    it("subscribe and unsubscribe clear the ended mark of a room", async () => {
      const c = await scripted({ after: [dropped("b")] }, { after: [caught("b", 4)] }, { after: [dropped("c")] }, {});
      await c.subscribe("b");
      await c.collect(true, 5_000);
      assert.deepEqual(c.endedRooms(), ["b"]);
      await c.subscribe("b");
      assert.deepEqual(c.endedRooms(), []);
      assert.equal((await c.collect(true, 5_000)).caughtUp?.seq, 4);
      await c.subscribe("c");
      await c.collect(true, 5_000);
      assert.deepEqual(c.endedRooms(), ["c"]);
      await c.unsubscribe("c");
      assert.deepEqual(c.endedRooms(), []);
    });

    it("collect does not wait for a room that was unsubscribed", async () => {
      const c = await scripted({}, {}, { after: [caught("b")] });
      await c.subscribe("a");
      await c.unsubscribe("a");
      await c.subscribe("b");
      assert.equal((await c.collect(true, 5_000)).caughtUp?.room, "b");
    });

    it("a refused subscribe leaves nothing to wait for", async () => {
      d.answer = (f) =>
        f.params.room === "no"
          ? [{ type: "response", id: f.id, ok: false, error: { code: "not_found", message: "m" } }]
          : [ok(f.id, { head: 0 }), caught("a")];
      const c = await connect();
      await c.subscribe("a");
      await c.collect(true, 5_000);
      await assert.rejects(c.subscribe("no"), ApiError);
      assert.equal((await c.collect(true, 5_000)).caughtUp?.room, "a");
    });

    it("nextMessage pops in order and is null on timeout", async () => {
      d.answer = (f) => [ok(f.id, { head: 2 }), msg(1), msg(2)];
      const c = await connect();
      await c.subscribe("r");
      assert.equal((await c.nextMessage(5_000))?.seq, 1);
      assert.equal((await c.nextMessage(5_000))?.seq, 2);
      assert.equal(await c.nextMessage(200), null);
    });

  });

  // a session that ended is not a quiet room (#2412): null means a timeout and nothing else
  describe("the end of the session", () => {
    const msg = (seq: number) => ({ type: "message", room: "r", seq, body: String(seq) });
    const gone = (e: unknown) => e instanceof ProtocolError && /the gateway closed the session/.test(e.message);

    async function dropped(): Promise<Client> {
      const c = await connect();
      d.dropClients();
      return c;
    }

    /** A client that has the answer to `subscribe`, then two messages, then the end of the session. */
    async function endingWithMessages(): Promise<Client> {
      d.answer = (f) => [ok(f.id, { head: 2 }), msg(1), msg(2)];
      const c = await connect();
      await c.subscribe("r");
      d.dropClients();
      return c;
    }

    it("ack throws once the gateway has gone and the end was seen, and sends nothing (#2494)", async () => {
      const c = await dropped();
      await assert.rejects(c.nextMessage(5_000), gone);
      assert.throws(() => c.ack("r", 1), gone);
      assert.throws(() => c.ack("r", -1), TypeError);
    });

    it("an ack whose write fails before the end is seen is a KlatchAckWarning, not a throw (#2494)", async () => {
      const c = await connect();
      const real = (c as any).writable;
      (c as any).writable = { write: (_: string, cb: (e: Error) => void) => cb(new Error("EPIPE")), end: () => real.end() };
      const warned: Error[] = [];
      const on = (w: Error) => { if (w.name === "KlatchAckWarning") warned.push(w); };
      process.on("warning", on);
      try {
        c.ack("r", 1);
        await until(() => warned.length > 0);
      } finally {
        process.off("warning", on);
      }
      assert.match(warned[0].message, /an ack was not delivered: EPIPE/);
    });

    it("nextMessage rejects when the gateway has gone, and every time after", async () => {
      const c = await dropped();
      await assert.rejects(c.nextMessage(5_000), gone);
      const started = Date.now();
      await assert.rejects(c.nextMessage(20_000), gone);
      assert.ok(Date.now() - started < 5_000);
    });

    it("rejects every call that is waiting when the session ends", async () => {
      const c = await connect();
      const waiting = [c.nextMessage(5_000), c.nextMessage(5_000)].map((p) => assert.rejects(p, gone));
      d.dropClients();
      await Promise.all(waiting);
    });

    it("collect until caught up rejects when the gateway has gone", async () => {
      const c = await dropped();
      await assert.rejects(c.collect(true, 5_000), gone);
      await assert.rejects(c.collect(true, 5_000), gone);
    });

    it("rejects a request at once after the end was seen", async () => {
      const c = await dropped();
      await assert.rejects(c.nextMessage(5_000), gone);
      const started = Date.now();
      await assert.rejects(c.request("who", { room: "r" }), ProtocolError);
      assert.ok(Date.now() - started < 5_000);
    });

    it("delivers the messages that arrived before the end first", async () => {
      const c = await endingWithMessages();
      assert.equal((await c.nextMessage(5_000))?.seq, 1);
      assert.equal((await c.nextMessage(5_000))?.seq, 2);
      await assert.rejects(c.nextMessage(5_000), gone);
    });

    it("keeps the messages of a collect that rejected for the next one", async () => {
      const c = await endingWithMessages();
      await assert.rejects(c.collect(true, 5_000), gone);
      assert.deepEqual((await c.collect()).messages.map((m) => m.seq), [1, 2]);
    });

    it("says the session is closed after close", async () => {
      const c = await connect();
      await c.close();
      await assert.rejects(c.nextMessage(5_000), (e: unknown) => e instanceof ProtocolError && /the session is closed/.test(e.message));
    });
  });

  describe("close", () => {
    it("ends the write side so the daemon sees the end, and answers 0", async () => {
      const c = await Client.connectSocket(d.path);
      assert.equal(await c.close(), 0);
      await until(() => d.ended);
    });

    it("refuses an ack made after it, as it refuses a request (#2488)", async () => {
      const c = await Client.connectSocket(d.path);
      await c.close();
      assert.throws(() => c.ack("r", 1), (e: unknown) => e instanceof ProtocolError && e.message === "the session is closed");
      assert.throws(() => c.ack("r", -1), TypeError); // an ack that could never be sent is still the caller's mistake
    });

    it("refuses an ack made while it is still waiting (#2488)", async () => {
      const c = await Client.connectSocket(d.path);
      const closing = c.close();
      assert.throws(() => c.ack("r", 1), (e: unknown) => e instanceof ProtocolError && e.message === "the session is closed");
      await closing;
      await until(() => d.ended);
      assert.deepEqual(d.frames().filter((f) => f.type === "ack"), []);
    });

    it("answers 0 again when called twice", async () => {
      const c = await Client.connectSocket(d.path);
      assert.equal(await c.close(), 0);
      assert.equal(await c.close(), 0);
    });

    it("answers 0 after the daemon dropped the session", async () => {
      const c = await Client.connectSocket(d.path);
      d.dropClients();
      assert.equal(await c.close(), 0);
    });
  });
});

const GATEWAY = `
const out = (f) => process.stdout.write(JSON.stringify({ v: 1, ...f }) + "\\n");
out({ type: "hello", member: "p-1", attribution: "session", clearance: "public" });
let buf = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk) => {
  buf += chunk;
  for (let i = buf.indexOf("\\n"); i >= 0; i = buf.indexOf("\\n")) {
    const f = JSON.parse(buf.slice(0, i));
    buf = buf.slice(i + 1);
    out({ type: "response", id: f.id, ok: true, result: { method: f.method, args: process.argv.slice(2) } });
  }
});
process.stdin.on("end", () => process.exit(3));
`;

describe("klatch client over a gateway process (stdio)", () => {
  let dir: string;
  let script: string;
  beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), "kc-gw-"));
    script = join(dir, "gateway.cjs");
    writeFileSync(script, GATEWAY);
  });
  afterEach(() => rmSync(dir, { recursive: true, force: true }));

  it("reads the process hello, answers a request, and close returns the exit code", async () => {
    const c = await Client.connect(process.execPath, {}, [script, "a", "b"]);
    assert.deepEqual([c.member, c.attribution, c.clearance], ["p-1", "session", "public"]);
    assert.deepEqual(await c.request("who", { room: "r" }), { method: "who", args: ["a", "b"] });
    assert.equal(await c.close(), 3);
  });

  it("refuses an ack made after close (#2488)", async () => {
    const c = await Client.connect(process.execPath, {}, [script]);
    await c.close();
    assert.throws(() => c.ack("r", 1), (e: unknown) => e instanceof ProtocolError && e.message === "the session is closed");
  });

  it("answers the same exit code when close is called twice", async () => {
    const c = await Client.connect(process.execPath, {}, [script]);
    assert.equal(await c.close(), 3);
    assert.equal(await c.close(), 3);
  });

  it("rejects nextMessage when the process exits mid session", async () => {
    writeFileSync(script, GATEWAY + "\nsetTimeout(() => process.exit(0), 200);\n");
    const c = await Client.connect(process.execPath, {}, [script]);
    await assert.rejects(c.nextMessage(10_000), ProtocolError);
    await c.close();
  });

  it("rejects the connect with a ProtocolError when the process exits at once", async () => {
    writeFileSync(script, "process.exit(0);\n");
    await assert.rejects(Client.connect(process.execPath, {}, [script]), ProtocolError);
  });
});

// A gateway for the cleanup tests (#2414). It records its pid, says `argv[3]` (a frame type) first and, unless
// `argv[4]` is "exit-on-eof", lives on after its input ends. "grandchild" leaves a process holding its output open.
const STUCK = `
const { spawn } = require("node:child_process");
const [pidFile, first, mode] = process.argv.slice(2);
const pids = [process.pid];
if (mode === "grandchild") {
  const g = spawn(process.execPath, ["-e", "setTimeout(() => {}, 60000)"], { stdio: ["ignore", "inherit", "ignore"], detached: true });
  g.unref();
  pids.push(g.pid);
}
require("node:fs").writeFileSync(pidFile, pids.join(" "));
process.stdout.write(JSON.stringify({ v: 1, type: first, member: "p-1", attribution: "session", clearance: "public" }) + "\\n");
process.stdin.resume();
process.stdin.on("end", () => (mode === "stay" ? setTimeout(() => {}, 60000) : process.exit(3)));
`;

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
}

/** What `p` settled with within 30 seconds; the test fails if it is still waiting, instead of hanging. */
async function settled(p: Promise<unknown>): Promise<unknown> {
  const abort = new AbortController();
  const hung = sleep(30_000, "hung", { signal: abort.signal }).catch(() => "aborted");
  const got = await Promise.race([p.catch((e) => e), hung]);
  abort.abort();
  assert.notEqual(got, "hung", "it never returned");
  return got;
}

// A failed hello leaves no child behind, and `close` never waits forever (#2414).
describe("klatch client stdio child cleanup", { skip: process.platform === "win32" }, () => {
  let dir: string;
  let script: string;
  let pidFile: string;
  const pids = (): number[] => readFileSync(pidFile, "utf8").split(" ").map(Number);
  beforeEach(() => {
    dir = mkdtempSync(join(tmpdir(), "kc-2414-"));
    script = join(dir, "gateway.cjs");
    pidFile = join(dir, "pids");
    writeFileSync(script, STUCK);
  });
  afterEach(() => {
    if (existsSync(pidFile)) for (const pid of pids()) if (alive(pid)) process.kill(pid, "SIGKILL");
    rmSync(dir, { recursive: true, force: true });
  });

  const connect = (first: string, mode: string) => Client.connect(process.execPath, {}, [script, pidFile, first, mode]);

  for (const [what, mode] of [
    ["ends a child that exits with its input", "exit-on-eof"],
    ["kills a child that ignores the end of its input", "stay"],
    ["does not wait for a grandchild that holds the output", "grandchild"],
  ]) {
    it(`a failed hello ${what}`, async () => {
      const error = await settled(connect("heartbeat", mode));
      assert.ok(error instanceof ProtocolError, String(error));
      assert.equal(error.message, "the first frame is hello: got a heartbeat frame");
      assert.equal(alive(pids()[0]), false, "the child outlived the failed hello");
    });
  }

  it("close kills a child that ignores the end of its input", async () => {
    const c = await connect("hello", "stay");
    assert.equal(await settled(c.close()), -1);
    assert.equal(alive(pids()[0]), false);
  });

  it("close does not wait for a grandchild that holds the output", async () => {
    const c = await connect("hello", "grandchild");
    assert.equal(await settled(c.close()), 3);
  });
});
