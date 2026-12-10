// The HTTP and server-sent-events transport of the TypeScript client (#1114) for `klatch-server http` (#1059). Run from
// this directory: node --experimental-strip-types --test http.test.ts
//
// The success path runs against a small in-process server that speaks the same wire (`GET /v1/stream` as server-sent
// events with `X-Klatch-Session`, `POST /v1/frames` with that header), because it can drop a stream
// on demand. The whole conformance scenario over the real `klatch-server http`, with a credential issued per member in
// a throwaway store, is in conformance.test.ts (#1123). The refusal path also runs against the real server here. Every wait has a deadline, no test reads a stream to its end, and every error is injected, not provoked
// from the platform (a peer that dies is ECONNRESET on Linux and a clean end on macOS).
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, openSync, readFileSync, rmSync } from "node:fs";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { afterEach, beforeEach, describe, it } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { ApiError, Client, ProtocolError } from "./klatch.ts";
import "./socket.test.ts"; // CI names only this file and conformance.test.ts: the socket characterisation tests ride with it
import "./request_deadline.test.ts"; // the request deadline and refused-line tests (#1877) ride with it too
import "./concurrent.test.ts"; // calls that overlap on one client (#2410) ride with it too

const here = dirname(fileURLToPath(import.meta.url));
const SERVER_BIN = process.env.KLATCH_SERVER_BIN || resolve(here, "../../proto/target/debug/klatch-server");
const TOKEN = "tok-secret-1";
const WAIT = 5_000;

type Msg = { v: 1; type: "message"; room: string; seq: number; id: string; sender: string; attribution: string; label: string; body: string; ts: number };
type Session = { res: ServerResponse; subs: Set<string> };
type Recorded = { method: string; url: string; headers: IncomingMessage["headers"]; body: string };

function sse(frame: Record<string, unknown>): string {
  let head = `event: ${frame.type}\n`;
  if (frame.type === "message") head += `id: ${frame.room}:${frame.seq}\n`;
  return `${head}data: ${JSON.stringify(frame)}\n\n`;
}

/** Poll `cond` until it holds, with a deadline. */
async function until(cond: () => boolean, ms = WAIT): Promise<void> {
  const end = Date.now() + ms;
  while (!cond()) {
    if (Date.now() > end) throw new Error("the condition never held");
    await sleep(10);
  }
}

class FakeServer {
  member = "w-1";
  rooms = new Map<string, Msg[]>();
  sessions = new Map<string, Session>();
  requests: Recorded[] = [];
  postsRefused = 0;
  /** A post holding a frame this answers true for is not answered: its response waits in `heldPosts`. */
  holds: (frame: any) => boolean = () => false;
  heldPosts: ServerResponse[] = [];
  /** The ack frames of the accepted posts, with the session each came on. */
  acks: { session: string; room: string; seq: number }[] = [];
  /** A post holding a frame this answers true for is answered 500 and not handled. */
  fails: (frame: any) => boolean = () => false;
  /** A request this answers true for is answered with an error on the stream and not run. */
  refuses: (frame: any) => boolean = () => false;
  /** A request this answers true for is taken (202) and never answered, as when its answer is lost with the stream. */
  silent: (frame: any) => boolean = () => false;
  /** A request this answers true for is refused as an unreadable line: a refusal with no `request`, and no answer. */
  unreadable: (frame: any) => boolean = () => false;
  opened = 0;
  /** While true, a stream is not answered: its response waits in `held` for `answerHeld`. */
  holdStreams = false;
  held: ServerResponse[] = [];
  /** While true, a stream is answered 503. */
  refuseStreams = false;
  refused = 0;
  port = 0;
  private http: Server;

  constructor() {
    this.http = createServer((req, res) => this.route(req, res));
  }

  async listen(): Promise<void> {
    await new Promise<void>((r) => this.http.listen(0, "127.0.0.1", r));
    this.port = (this.http.address() as { port: number }).port;
  }

  get url() {
    return `http://127.0.0.1:${this.port}`;
  }

  private authorized(req: IncomingMessage) {
    return req.headers.authorization === `Bearer ${TOKEN}` && req.headers["x-klatch-member"] === this.member;
  }

  private reply(res: ServerResponse, status: number, body = "") {
    res.writeHead(status, { "Content-Length": Buffer.byteLength(body), Connection: "close" });
    res.end(body);
  }

  private route(req: IncomingMessage, res: ServerResponse) {
    const chunks: Buffer[] = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => {
      const body = Buffer.concat(chunks).toString();
      this.requests.push({ method: req.method ?? "", url: req.url ?? "", headers: req.headers, body });
      if (!this.authorized(req)) return this.reply(res, 401, "unauthorized");
      if (req.method === "GET" && req.url === "/v1/stream") return this.stream(res);
      if (req.method === "POST" && req.url === "/v1/frames") return this.frames(req, res, body);
      this.reply(res, 404, "not found");
    });
  }

  private stream(res: ServerResponse) {
    if (this.holdStreams) return void this.held.push(res);
    if (this.refuseStreams) {
      this.refused++;
      return this.reply(res, 503, "unavailable");
    }
    this.answerStream(res);
  }

  /** Answer the oldest held stream. */
  answerHeld() {
    this.answerStream(this.held.shift()!);
  }

  private answerStream(res: ServerResponse) {
    const id = `s${++this.opened}`;
    res.writeHead(200, { "Content-Type": "text/event-stream", "X-Klatch-Session": id, Connection: "close" });
    this.sessions.set(id, { res, subs: new Set() });
    res.on("close", () => this.sessions.delete(id));
    res.write(sse({ v: 1, type: "hello", member: this.member, attribution: "verified", clearance: "public" }));
    res.write(": a comment line the client ignores\n\n");
  }

  private frames(req: IncomingMessage, res: ServerResponse, body: string) {
    const session = this.sessions.get(String(req.headers["x-klatch-session"]));
    if (!session) return this.reply(res, 404, "no such session");
    if (this.postsRefused > 0) {
      this.postsRefused--;
      return this.reply(res, 429, "the session is busy; retry");
    }
    const frames = body.split("\n").filter((l) => l.trim()).map((l) => JSON.parse(l));
    if (frames.some((f) => this.fails(f))) return this.reply(res, 500, "failed");
    if (frames.some((f) => this.holds(f))) return void this.heldPosts.push(res);
    for (const f of frames) if (f.type === "ack") this.acks.push({ session: String(req.headers["x-klatch-session"]), room: f.room, seq: f.seq });
    for (const f of frames) this.handle(session, f);
    this.reply(res, 202);
  }

  private message(room: string, seq: number, body: string): Msg {
    return { v: 1, type: "message", room, seq, id: `m${seq}`, sender: "other", attribution: "verified", label: "public", body, ts: seq };
  }

  private handle(session: Session, frame: any) {
    if (frame.type !== "request") return;
    const { method, params, id } = frame;
    if (this.silent(frame)) return;
    if (this.unreadable(frame)) return void session.res.write(sse({ v: 1, type: "refusal", rule: "protocol.decode", reason: "unreadable" }));
    if (this.refuses(frame)) return void session.res.write(sse({ v: 1, type: "response", id, ok: false, error: { code: "refused", message: "no" } }));
    const { result, replay } = this.act(method, params, session);
    session.res.write(sse({ v: 1, type: "response", id, ok: true, result }));
    if (method !== "subscribe") return;
    for (const m of replay) session.res.write(sse(m));
    session.res.write(sse({ v: 1, type: "caught_up", room: params.room, head: result.head }));
  }

  /** What a request does to the rooms: its result and the messages to replay. */
  private act(method: string, params: any, session: Session): { result: Record<string, unknown>; replay: Msg[] } {
    if (method === "post") return this.actPost(params);
    if (method === "subscribe") return this.actSubscribe(params, session);
    if (method === "unsubscribe") session.subs.delete(params.room);
    return { result: {}, replay: [] };
  }

  private actPost(params: any) {
    const msgs = this.rooms.get(params.room) ?? [];
    this.rooms.set(params.room, msgs);
    msgs.push(this.message(params.room, msgs.length + 1, params.body));
    for (const s of this.sessions.values()) if (s.subs.has(params.room)) s.res.write(sse(msgs[msgs.length - 1]));
    return { result: { seq: msgs.length, id: `m${msgs.length}` }, replay: [] as Msg[] };
  }

  private actSubscribe(params: any, session: Session) {
    session.subs.add(params.room);
    const msgs = this.rooms.get(params.room) ?? [];
    this.rooms.set(params.room, msgs);
    return { result: { head: msgs.length }, replay: msgs.filter((m) => m.seq > params.from_seq) };
  }

  say(room: string, body: string) {
    const msgs = this.rooms.get(room) ?? [];
    this.rooms.set(room, msgs);
    msgs.push(this.message(room, msgs.length + 1, body));
    for (const s of this.sessions.values()) if (s.subs.has(room)) s.res.write(sse(msgs[msgs.length - 1]));
  }

  /** End every open stream the way a peer that goes away does (a clean end of the body). */
  dropStreams() {
    for (const s of this.sessions.values()) s.res.end();
  }

  subscribes(): Record<string, unknown>[] {
    const out: Record<string, unknown>[] = [];
    for (const r of this.requests) {
      if (r.method !== "POST") continue;
      for (const line of r.body.split("\n").filter((l) => l.trim())) {
        const f = JSON.parse(line);
        if (f.method === "subscribe") out.push(f.params);
      }
    }
    return out;
  }

  async close() {
    this.dropStreams();
    this.http.closeAllConnections();
    await new Promise<void>((r) => this.http.close(() => r()));
  }
}

describe("klatch client over HTTP and server-sent events", () => {
  let server: FakeServer;
  let clients: Client[];
  beforeEach(async () => {
    server = new FakeServer();
    await server.listen();
    clients = [];
  });
  afterEach(async () => {
    for (const c of clients) await c.close();
    await server.close();
  });

  async function connect(opts: Record<string, unknown> = {}): Promise<Client> {
    const c = await Client.connectHttp(server.url, { member: "w-1", token: TOKEN, ...opts });
    clients.push(c);
    return c;
  }

  it("reads the hello first, and who you are comes from the credential", async () => {
    const c = await connect();
    assert.deepEqual([c.member, c.attribution, c.clearance], ["w-1", "verified", "public"]);
    const get = server.requests[0];
    assert.deepEqual([get.method, get.url], ["GET", "/v1/stream"]);
    assert.equal(get.headers.authorization, `Bearer ${TOKEN}`);
    assert.equal(get.headers["x-klatch-member"], "w-1");
  });

  it("sends a request as a POST with the session header and gets the response on the stream", async () => {
    const c = await connect();
    assert.equal((await c.post("lobby", "hello")).seq, 1);
    const post = server.requests.find((r) => r.method === "POST")!;
    assert.equal(post.url, "/v1/frames");
    assert.equal(post.headers["x-klatch-session"], "s1");
    assert.equal(post.headers.authorization, `Bearer ${TOKEN}`);
    const frame = JSON.parse(post.body);
    assert.deepEqual([frame.v, frame.type, frame.method], [1, "request", "post"]);
  });

  it("gives history then live messages with the server's sequence numbers", async () => {
    server.say("lobby", "one");
    server.say("lobby", "two");
    const c = await connect();
    await c.subscribe("lobby", 0);
    const got = await c.collect(true, WAIT);
    assert.deepEqual(got.messages.map((m) => m.seq), [1, 2]);
    assert.ok(got.caughtUp);
    server.say("lobby", "three");
    assert.equal((await c.nextMessage(WAIT))?.seq, 3);
  });

  it("ignores a comment line", async () => {
    const c = await connect();
    assert.equal((await c.post("lobby", "x")).seq, 1);
  });

  it("reconnects after a dropped stream and resubscribes from the last seq, without a repeat", async () => {
    const c = await connect();
    await c.subscribe("lobby", 0);
    await c.post("lobby", "one");
    await c.post("lobby", "two");
    assert.deepEqual([(await c.nextMessage(WAIT))?.seq, (await c.nextMessage(WAIT))?.seq], [1, 2]);
    server.dropStreams();
    await until(() => server.subscribes().length >= 2);
    assert.deepEqual(server.subscribes()[1], { room: "lobby", from_seq: 2 });
    assert.equal(server.opened, 2);
    server.say("lobby", "three");
    assert.equal((await c.nextMessage(WAIT))?.seq, 3);
    assert.equal(await c.nextMessage(300), null);
    assert.equal((await c.post("lobby", "four")).seq, 4);
  });

  it("fails a request whose answer was lost with the stream, and a later unreadable line is refused on its own (#2540)", async () => {
    const c = await connect({ reconnectDelayMs: 10 });
    server.silent = (f) => f.method === "lost";
    server.unreadable = (f) => f.method === "bad";
    const lost = c.request("lost").then(
      () => assert.fail("answered"),
      (e) => e,
    );
    await until(() => server.requests.some((r) => r.body.includes('"lost"')));
    server.dropStreams();
    await until(() => server.opened >= 2);
    const bad = c.request("bad").then(
      () => assert.fail("answered"),
      (e) => e,
    );
    const [e, refused] = await Promise.all([lost, bad]);
    assert.ok(e instanceof ProtocolError && !(e instanceof ApiError), String(e));
    assert.ok(refused instanceof ApiError && refused.code === "protocol.decode", String(refused));
    assert.equal((await c.post("lobby", "after")).seq, 1);
  });

  it("does not fail a request that was still waiting to be posted when the stream dropped (#2540)", async () => {
    const c = await connect({ connectTimeoutMs: 60_000 });
    server.holdStreams = true;
    server.dropStreams();
    await until(() => server.held.length === 1);
    const later = c.post("lobby", "queued"); // its post waits for the new session
    await sleep(50);
    server.answerHeld();
    assert.equal((await later).seq, 1);
  });

  it("does not resubscribe a room that was unsubscribed", async () => {
    const c = await connect();
    await c.subscribe("lobby", 0);
    await c.unsubscribe("lobby");
    server.dropStreams();
    await until(() => server.opened >= 2);
    assert.equal(server.subscribes().length, 1);
  });

  /** Drop the stream; what was subscribed on the new session once `room` is live again on it. */
  async function resubscribed(c: Client, room: string) {
    const before = server.subscribes().length;
    server.dropStreams();
    await until(() => [...server.sessions].some(([id, s]) => id !== "s1" && s.subs.has(room)));
    server.say(room, "after");
    assert.equal((await c.nextMessage(WAIT))?.body, "after");
    await sleep(100); // the resubscribes go out one after another: time for any that should not
    return server.subscribes().slice(before);
  }

  it("does not resubscribe a room whose subscribe post failed (#2473)", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    server.fails = (f) => f.params?.room === "bad";
    await assert.rejects(c.subscribe("bad", 0), /answered 500/);
    server.fails = () => false;
    await c.subscribe("lobby", 0);
    assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 0 }]);
  });

  for (const how of ["fails", "refuses"] as const) {
    it(`reports a resubscribe that ${how}, still resubscribes the rooms after it, and retries it on the next reconnect (#2485)`, async () => {
      const c = await connect();
      for (const room of ["a", "b", "c"]) await c.subscribe(room, 0);
      server[how] = (f) => f.method === "subscribe" && f.params?.room === "b";
      server.dropStreams();
      await until(() => server.sessions.get("s2")?.subs.has("c") === true); // the room after the failed one
      assert.equal(server.sessions.get("s2")!.subs.has("b"), false);
      server.say("a", "after");
      assert.equal((await c.nextMessage(WAIT))?.body, "after");
      assert.deepEqual(c.endedRooms(), ["b"]); // the caller can tell it from a quiet room
      assert.deepEqual(c.refusals.map((r) => r.rule), ["stream.backend"]);
      server[how] = () => false;
      server.dropStreams();
      await until(() => ["a", "b", "c"].every((r) => server.sessions.get("s3")?.subs.has(r) === true)); // retried
    });
  }

  it("resubscribes a room subscribed beyond its head from the head (#2648)", async () => {
    const c = await connect();
    await c.subscribe("lobby", 1000);
    assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 0 }]);
  });

  it("does not resubscribe a room whose subscribe was answered with an error (#2473)", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    server.refuses = (f) => f.params?.room === "bad";
    await assert.rejects(c.subscribe("bad", 0), ApiError);
    server.refuses = () => false;
    await c.subscribe("lobby", 0);
    assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 0 }]);
  });

  for (const how of ["fails", "refuses"] as const) {
    it(`keeps the resume point of the first subscribe when a second one ${how} (#2473)`, async () => {
      server.say("lobby", "one");
      const c = await connect();
      c.requestTimeoutMs = WAIT;
      await c.subscribe("lobby", 0);
      assert.equal((await c.nextMessage(WAIT))?.seq, 1);
      server[how] = (f) => f.method === "subscribe";
      await assert.rejects(c.subscribe("lobby", 0));
      server[how] = () => false;
      assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 1 }]);
    });
  }

  it("does not bring a room back when it was unsubscribed before the subscribe was answered (#2473)", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    await c.subscribe("lobby", 0);
    // both lines are written before either is answered
    const subscribing = c.subscribe("gone", 0);
    const unsubscribing = c.unsubscribe("gone");
    await Promise.allSettled([subscribing, unsubscribing]);
    assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 0 }]);
  });

  it("resubscribes a room whose unsubscribe post failed (#2484)", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    await c.subscribe("lobby", 0);
    server.fails = (f) => f.method === "unsubscribe";
    await assert.rejects(c.unsubscribe("lobby"), /answered 500/);
    server.fails = () => false;
    assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 0 }]);
  });

  it("resubscribes a room whose unsubscribe was answered with an error (#2484)", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    await c.subscribe("lobby", 0);
    server.refuses = (f) => f.method === "unsubscribe";
    await assert.rejects(c.unsubscribe("lobby"), ApiError);
    server.refuses = () => false;
    assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 0 }]);
  });

  it("keeps a subscribe made after an unsubscribe when the unsubscribe is answered (#2484)", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    await c.subscribe("lobby", 0);
    await c.unsubscribe("lobby");
    await c.subscribe("lobby", 0);
    assert.deepEqual(await resubscribed(c, "lobby"), [{ room: "lobby", from_seq: 0 }]);
  });

  it("treats an error injected into the stream as a dropped stream, not a crash", async () => {
    const c = await connect();
    await c.subscribe("lobby", 0);
    await c.post("lobby", "one");
    assert.equal((await c.nextMessage(WAIT))?.seq, 1);
    // what Linux reports for a peer that died: an error event on the stream (raised here, on every platform)
    const stream = (c as unknown as { httpStream: { destroy(e: Error): void } }).httpStream;
    stream.destroy(Object.assign(new Error("read ECONNRESET"), { code: "ECONNRESET" }));
    await until(() => server.opened >= 2);
    assert.deepEqual(server.subscribes()[1], { room: "lobby", from_seq: 1 });
    server.say("lobby", "two");
    assert.equal((await c.nextMessage(WAIT))?.seq, 2);
    assert.equal(await c.nextMessage(300), null);
  });

  it("ends the session with a ProtocolError when the server stays gone", async () => {
    const c = await connect({ reconnectAttempts: 2, reconnectDelayMs: 10 });
    await server.close();
    await assert.rejects(c.post("lobby", "x"), ProtocolError);
  });

  it("rejects nextMessage, not null, when the stream cannot be reopened", async () => {
    const c = await connect({ reconnectAttempts: 2, reconnectDelayMs: 10 });
    await c.subscribe("lobby", 0);
    await server.close();
    for (let i = 0; i < 2; i++) await assert.rejects(c.nextMessage(WAIT), ProtocolError);
  });

  it("retries a busy session, and a post to an ended session is a ProtocolError", async () => {
    const c = await connect();
    server.postsRefused = 2;
    assert.equal((await c.post("lobby", "x")).seq, 1);
    server.sessions.clear();
    await assert.rejects(c.post("lobby", "y"), ProtocolError);
  });

  /** The process warnings of type `KlatchAckWarning` raised while `body` runs. */
  async function ackWarnings(body: (seen: Error[]) => Promise<void>): Promise<void> {
    const seen: Error[] = [];
    const note = (w: Error) => void (w.name === "KlatchAckWarning" && seen.push(w));
    process.on("warning", note);
    try {
      await body(seen);
    } finally {
      process.off("warning", note);
    }
  }

  // The posts go out one at a time, so the ack has failed before the next request's line is even sent (#2415).
  it("does not fail the next request with an ack the server refused", async () => {
    const c = await connect();
    server.fails = (f) => f.type === "ack";
    c.ack("lobby", 5);
    assert.equal((await c.post("lobby", "x")).seq, 1);
    assert.equal((await c.post("lobby", "y")).seq, 2);
  });

  it("reports an ack that failed while nothing was waiting as a warning, and the next request is unharmed", async () => {
    const c = await connect();
    server.fails = (f) => f.type === "ack";
    await ackWarnings(async (seen) => {
      c.ack("lobby", 5);
      await until(() => seen.length === 1);
      assert.match(seen[0].message, /ack.*500/);
      assert.equal((await c.post("lobby", "x")).seq, 1);
    });
  });

  it("delivers an ack made just before close(), with no warning (#2472)", async () => {
    const c = await connect();
    await ackWarnings(async (seen) => {
      c.ack("lobby", 5);
      assert.equal(await c.close(), 0);
      assert.deepEqual(server.acks, [{ session: "s1", room: "lobby", seq: 5 }]);
      await sleep(50);
      assert.equal(seen.length, 0);
    });
  });

  it("sends every queued line, in order, before close() drops the stream (#2472)", async () => {
    const c = await connect();
    c.ack("lobby", 1);
    const posting = c.post("lobby", "x").catch(() => null); // answered or not, its line goes out
    c.ack("lobby", 2);
    server.postsRefused = 2; // a busy session is retried during the close too
    await c.close();
    await posting;
    assert.deepEqual(server.acks.map((a) => a.seq), [1, 2]);
    assert.equal(server.rooms.get("lobby")?.length, 1);
  });

  it("refuses an ack made during or after close(), sending nothing and warning of nothing (#2488)", async () => {
    const c = await connect();
    await ackWarnings(async (seen) => {
      const closing = c.close();
      assert.throws(() => c.ack("lobby", 5), (e: unknown) => e instanceof ProtocolError && e.message === "the session is closed");
      await closing;
      assert.throws(() => c.ack("lobby", 6), (e: unknown) => e instanceof ProtocolError && e.message === "the session is closed");
      await sleep(50);
      assert.deepEqual(server.acks, []);
      assert.equal(seen.length, 0);
    });
  });

  it("warns of an ack that fails while close() waits for it (#2472)", async () => {
    const c = await connect();
    server.fails = (f) => f.type === "ack";
    await ackWarnings(async (seen) => {
      c.ack("lobby", 5);
      await c.close();
      await until(() => seen.length === 1);
      assert.match(seen[0].message, /ack.*500/);
    });
  });

  /** Make `close()` give up on queued lines after `ms` instead of its 10 seconds. */
  function closeDeadline(c: Client, ms: number) {
    (c as unknown as { http: { closeTimeoutMs: number } }).http.closeTimeoutMs = ms;
  }

  it("close() gives up on a post the server does not answer, and warns of each ack it dropped (#2472)", async () => {
    const c = await connect({ connectTimeoutMs: 60_000 }); // longer than WAIT: only close()'s deadline can end the post
    closeDeadline(c, 200);
    server.holds = (f) => f.type === "ack";
    await ackWarnings(async (seen) => {
      c.ack("lobby", 1);
      c.ack("lobby", 2); // queued behind the first, never sent
      let gone = false;
      await until(() => server.heldPosts.length === 1);
      server.heldPosts[0].on("close", () => (gone = true));
      const closed = await Promise.race([c.close(), sleep(WAIT, "still closing", { ref: false })]);
      assert.equal(closed, 0);
      await until(() => seen.length === 2);
      await until(() => gone); // the post under way was dropped, not left to its own timeout
      await until(() => server.sessions.size === 0);
      assert.equal(server.heldPosts.length, 1);
    });
  });

  it("close() during a reconnect sends a queued ack on the new session (#2472)", async () => {
    const { c } = await reconnecting();
    c.ack("lobby", 5);
    const closed = c.close();
    await sleep(50);
    server.holdStreams = false;
    server.answerHeld();
    assert.equal(await closed, 0);
    assert.deepEqual(server.acks, [{ session: "s2", room: "lobby", seq: 5 }]);
    await until(() => server.sessions.size === 0);
  });

  it("close() during a reconnect that does not finish warns of the queued ack and keeps no stream (#2472)", async () => {
    const { c, gone } = await reconnecting();
    closeDeadline(c, 200);
    await ackWarnings(async (seen) => {
      c.ack("lobby", 5);
      const closed = await Promise.race([c.close(), sleep(WAIT, "still closing", { ref: false })]);
      assert.equal(closed, 0);
      await until(() => seen.length === 1);
      await until(gone);
      assert.deepEqual(server.acks, []);
    });
  });

  it("gives a failed send to its own request, though another call has waited longer", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    await c.subscribe("lobby", 0);
    await c.collect(true, WAIT);
    server.fails = (f) => f.method === "post";
    const waiting = c.nextMessage(WAIT); // the older waiter
    await assert.rejects(c.post("lobby", "x"), (e: Error) => e instanceof ProtocolError && /answered 500/.test(e.message));
    server.say("lobby", "one");
    assert.equal((await waiting)?.body, "one");
  });

  it("fails only the request whose send failed when two are in flight", async () => {
    const c = await connect();
    c.requestTimeoutMs = WAIT;
    server.fails = (f) => f.params?.body === "bad";
    const bad = c.post("lobby", "bad");
    const good = c.post("lobby", "good");
    await assert.rejects(bad, /answered 500/);
    assert.equal((await good).seq, 1);
  });

  it("answers identity.refused for a bad credential and never repeats the token", async () => {
    await assert.rejects(Client.connectHttp(server.url, { member: "w-1", token: "wrong-token-value" }), (e: ApiError) => {
      assert.ok(e instanceof ApiError);
      assert.equal(e.code, "identity.refused");
      assert.ok(!String(e).includes("wrong-token-value"));
      return true;
    });
    await assert.rejects(Client.connectHttp(server.url, { member: "someone-else", token: TOKEN }), (e: ApiError) => {
      assert.equal(e.code, "identity.refused");
      assert.ok(!String(e).includes(TOKEN));
      return true;
    });
  });

  it("refuses a member without a token, or the reverse, before anything is sent", async () => {
    for (const id of [{ member: "w-1" }, { token: "t" }, {}]) {
      await assert.rejects(Client.connectHttp(server.url, id), TypeError);
    }
    assert.equal(server.requests.length, 0);
  });

  it("accepts only a plain http loopback url", async () => {
    for (const url of ["https://127.0.0.1:1", "http://example.com:80", "ftp://127.0.0.1:1", "127.0.0.1:1"]) {
      await assert.rejects(Client.connectHttp(url, { member: "w-1", token: TOKEN }), TypeError, url);
    }
    assert.equal(server.requests.length, 0);
  });

  it("rejects when nothing listens on the port", async () => {
    const port = server.port;
    await server.close();
    await assert.rejects(Client.connectHttp(`http://127.0.0.1:${port}`, { member: "w-1", token: TOKEN, connectTimeoutMs: 2000 }));
  });

  /** A client whose stream was dropped and whose reconnect GET the server has not answered. */
  async function reconnecting(): Promise<{ c: Client; gone: () => boolean }> {
    const c = await connect({ connectTimeoutMs: 60_000 }); // longer than WAIT: only close() can end the held GET in time
    server.holdStreams = true;
    server.dropStreams();
    await until(() => server.held.length === 1);
    let gone = false;
    server.held[0].on("close", () => (gone = true));
    return { c, gone: () => gone };
  }

  it("close() during a reconnect drops the stream request that is not yet answered (#2416)", async () => {
    const { c, gone } = await reconnecting();
    assert.equal(await c.close(), 0);
    await until(gone);
  });

  it("close() during a reconnect leaves no stream when the answer is already on its way (#2416)", async () => {
    const { c, gone } = await reconnecting();
    server.answerHeld();
    const closed = c.close(); // in the same tick as the answer: the client cannot have read it yet
    assert.equal(await closed, 0);
    await until(gone);
    assert.equal(server.sessions.size, 0);
  });

  // A process of its own, because what is asked is whether anything keeps its event loop alive.
  it("close() between two reconnect attempts lets the process exit (#2416)", async () => {
    const script = `
      import { Client } from ${JSON.stringify(new URL("./klatch.ts", import.meta.url).href)};
      const c = await Client.connectHttp(${JSON.stringify(server.url)}, { member: "w-1", token: ${JSON.stringify(TOKEN)}, reconnectDelayMs: 600_000 });
      process.stdout.write("connected\\n");
      process.stdin.once("data", () => (process.stdin.destroy(), void c.close()));
    `;
    const child = spawn(process.execPath, ["--experimental-strip-types", "--input-type=module", "-e", script], { stdio: ["pipe", "pipe", "inherit"] });
    let out = "";
    let code: number | null = null;
    child.stdout!.on("data", (d) => (out += d));
    child.on("exit", (n) => (code = n));
    try {
      await until(() => out.includes("connected"), 30_000);
      server.refuseStreams = true;
      server.dropStreams();
      await until(() => server.refused === 1);
      child.stdin!.write("close\n");
      await until(() => code !== null, 30_000);
      assert.equal(code, 0);
    } finally {
      child.kill("SIGKILL");
    }
  });

  it("closes the session and answers zero, and a close is not a reconnect", async () => {
    const c = await connect();
    assert.equal(await c.close(), 0);
    await until(() => server.sessions.size === 0);
    assert.equal(server.opened, 1);
    assert.equal(await c.close(), 0);
  });
});

const built = existsSync(SERVER_BIN);
describe("klatch client over HTTP against the real server", { skip: !built }, () => {
  it("a credential the store does not know is identity.refused", async () => {
    const home = mkdtempSync(join(tmpdir(), "klatch-http-ts-"));
    const log = join(home, "err.log");
    const env = { PATH: "/usr/bin:/bin", HOME: home, KLATCH_HOME: home, KLATCH_KEY_DIR: join(home, "keys") };
    const proc = spawn(SERVER_BIN, ["http", "--listen", "127.0.0.1:0"], { env, stdio: ["ignore", "ignore", openSync(log, "w")] });
    try {
      let port = 0;
      const end = Date.now() + 60_000;
      let text = "";
      while (port === 0 && Date.now() < end) {
        text = readFileSync(log, "utf8");
        const m = /http listening on 127\.0\.0\.1:(\d+) [^\n]*\n/.exec(text);
        if (m) port = Number(m[1]);
        else await sleep(20);
      }
      assert.ok(port > 0, `the server never listened; its stderr was:\n${text}`);
      await assert.rejects(
        Client.connectHttp(`http://127.0.0.1:${port}`, { member: "w-1", token: "not-a-live-token", connectTimeoutMs: 10_000 }),
        (e: ApiError) => {
          assert.equal(e.code, "identity.refused");
          assert.ok(!String(e).includes("not-a-live-token"));
          return true;
        },
      );
    } finally {
      proc.kill("SIGKILL");
      rmSync(home, { recursive: true, force: true });
    }
  });
});
