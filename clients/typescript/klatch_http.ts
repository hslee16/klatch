// The HTTP transport of the klatch client: `klatch-server http` as a reader and a writer of frame lines, with the
// server-sent-events assembly and the reconnect that resubscribes. Private: `Client.connectHttp` is the way in.

import { request as httpRequest, type IncomingMessage } from "node:http";
import { PassThrough, Writable } from "node:stream";
import { setTimeout as sleep } from "node:timers/promises";
import { ProtocolError, ApiError, encodeLine, decodeServerFrame, PROTOCOL_VERSION, type Frame } from "./klatch_wire.ts";

/** What `Client.connectHttp` takes: the credential (a member and its token) and how patient to be. */
export type HttpOptions = {
  member?: string;
  token?: string;
  /** Milliseconds to wait for the server to answer a connect or a post (default 10000). */
  connectTimeoutMs?: number;
  /** Times to try to reopen a stream that ended without `close()` (default 5). */
  reconnectAttempts?: number;
  /** Base delay between those tries, multiplied by the try number (default 200). */
  reconnectDelayMs?: number;
};

/** Where an HTTP session goes and who it is. */
export type HttpTarget = { host: string; port: number; member: string; token: string };

/** How long an HTTP session waits to connect and how hard it tries to reopen a stream. */
export type HttpPatience = { connectTimeoutMs: number; reconnectAttempts: number; reconnectDelayMs: number };

/** How long `close()` waits for the lines still queued to be posted: the 10 seconds it allows the other transports. */
const CLOSE_TIMEOUT_MS = 10_000;

/** What an event ends with: its frame line, and whether it is the hello of a session. */
type FinishedEvent = { frame: string; hello: boolean };

/** Assembles the frame lines of a server-sent-events stream from its lines: the `data:` lines of an event, ended by a
 * blank line, are one frame line. The first frame of a session is its hello. */
class EventAssembler {
  private data: string[] = [];
  private first = true;

  /** Take one line of the stream. When it ends an event, that event; otherwise null. */
  feed(line: string): FinishedEvent | null {
    if (line === "") return this.data.length === 0 ? null : this.finishEvent();
    if (line.startsWith("data:")) this.data.push(line.slice(line[5] === " " ? 6 : 5));
    return null;
  }

  private finishEvent(): FinishedEvent {
    const frame = this.data.join("\n");
    this.data = [];
    const hello = this.first && /"type"\s*:\s*"hello"/.test(frame);
    this.first = false;
    return { frame, hello };
  }
}

/** Splits arriving text into complete lines (without the line break or a trailing CR), keeping the rest for next time. */
class LineSplitter {
  private buf = "";

  push(chunk: string): string[] {
    this.buf += chunk;
    const lines = this.buf.split("\n");
    this.buf = lines.pop() ?? "";
    return lines.map((l) => l.replace(/\r$/, ""));
  }
}

/** The request frames in some written text, one per line that holds one. */
function* requestFrames(text: string): Generator<any> {
  for (const line of text.split("\n")) {
    if (line.trim() === "") continue;
    let f: any;
    try {
      f = JSON.parse(line);
    } catch {
      continue;
    }
    if (f?.type === "request") yield f;
  }
}

/** The id of the request a written line holds, or null (an ack). */
function requestId(line: string): string | null {
  return requestFrames(line).next().value?.id ?? null;
}

/** What is told of a failed post: why, and the id of the request it held (null for an ack). */
export type SendErrorHandler = (e: Error, requestId: string | null) => void;

/** What is told of requests posted on a session whose stream ended: their answers cannot arrive (#2540). */
export type SessionLostHandler = (ids: string[]) => void;

/** The session a stream response opens, or the error its status or headers call for. */
function sessionOf(res: IncomingMessage): string {
  if (res.statusCode === 401) throw new ApiError("identity.refused", "the server refused the credential");
  const session = res.headers["x-klatch-session"];
  const usable = [res.statusCode === 200, typeof session === "string", session !== ""];
  if (!usable.every(Boolean)) throw new Error(`the server answered ${res.statusCode} to the stream`);
  return session as string;
}

/** `klatch-server http` as a readable of frame lines and a writable of frame lines (#1114). The stream is
 * `GET /v1/stream` with the credential; its `X-Klatch-Session` header names the session; the `data:` of each event is one
 * frame line exactly. Each written line is a `POST /v1/frames` with that header, in order; the answer comes on the
 * stream, as on the daemon's connection. A stream that ends without `shut()` (the server went away, a reset) is reopened,
 * the `hello` of the new session is dropped, and every subscribed room is resubscribed from the last `seq` seen in it,
 * so the caller sees no gap and no repeat. `drainAndShut()` posts what is queued before it ends the session (#2472). */
export class HttpTransport {
  readonly input = new PassThrough({ encoding: "utf8" });
  readonly output: Writable;
  stream: IncomingMessage | null = null;
  closed = false;
  closeTimeoutMs = CLOSE_TIMEOUT_MS;
  private queued: Promise<void> = Promise.resolve(); // settles once every line written so far was posted or reported
  private closing = new AbortController(); // aborted by `shut()`: ends the requests and a wait to reopen the stream
  private session = "";
  private ready: Promise<void> = Promise.resolve();
  private subs = new Map<string, number>(); // room -> the from_seq to resume from
  private asked = new Map<string, { room: string; fromSeq: number }>(); // subscribes not answered yet, by request id
  private leaving = new Map<string, { room: string; before: string[] }>(); // unsubscribes not answered yet, by request id, with the ids of the room's subscribes still asked when each was sent
  private resubs = new Map<string, string>(); // resubscribes not answered yet, by request id, with their room (#2485)
  private notices: string[] = []; // refusal lines to hand on after the frame being read: a room that could not be resubscribed
  private posted = new Set<string>(); // requests the server took (202) and has not answered on the stream yet
  private rid = 0;
  private done!: (code: number) => void;
  readonly exited = new Promise<number>((resolve) => (this.done = resolve));

  private target: HttpTarget;
  private patience: HttpPatience;
  private onSendError: SendErrorHandler;
  private onSessionLost: SessionLostHandler;

  // plain fields, not parameter properties: the tests run with Node's type stripping, which does not support them
  constructor(target: HttpTarget, patience: HttpPatience, onSendError: SendErrorHandler, onSessionLost: SessionLostHandler) {
    this.target = target;
    this.patience = patience;
    this.onSendError = onSendError;
    this.onSessionLost = onSessionLost;
    this.output = new Writable({
      write: (chunk, _enc, cb) => {
        const text = String(chunk);
        this.noteSent(text);
        // posts go out in order; a failed one is reported with the id of the request it held, if it held one (#2415)
        this.queued = this.queued.then(() => this.post(text)).catch((e) => this.sendFailed(e as Error, requestId(text)));
        cb();
      },
    });
    this.output.on("error", () => {});
  }

  private headers(): Record<string, string> {
    return { Authorization: `Bearer ${this.target.token}`, "X-Klatch-Member": this.target.member };
  }

  /** Open a session. Rejects with an ApiError (`identity.refused`) for a 401 and with the socket's error when nothing listens. */
  open(skipHello: boolean): Promise<void> {
    return new Promise((resolve, reject) => {
      const { host, port } = this.target;
      const req = httpRequest(
        { host, port, path: "/v1/stream", method: "GET", headers: { ...this.headers(), Accept: "text/event-stream" }, signal: this.closing.signal },
        (res) => {
          req.setTimeout(0);
          try {
            this.session = sessionOf(res);
          } catch (e) {
            res.resume();
            return reject(e);
          }
          this.stream = res;
          this.read(res, skipHello);
          resolve();
        },
      );
      req.setTimeout(this.patience.connectTimeoutMs, () => req.destroy(new Error("the server did not answer the connect in time")));
      req.on("error", reject);
      req.end();
    });
  }

  private read(res: IncomingMessage, skipHello: boolean) {
    res.setEncoding("utf8");
    const lines = new LineSplitter();
    const events = new EventAssembler();
    const end = () => {
      if (this.stream !== res) return;
      this.stream = null;
      // the new session never answers what the old one was asked: say so now, or it waits for a later line's refusal (#2540)
      const lost = [...this.posted];
      this.posted.clear();
      if (lost.length > 0) this.onSessionLost(lost);
      void this.reconnect();
    };
    res.on("data", (chunk: string) => {
      if (this.stream !== res) return;
      for (const line of lines.push(chunk)) this.accept(events.feed(line), skipHello);
    });
    res.on("end", end);
    res.on("close", end);
    res.on("error", end); // a reset (ECONNRESET on Linux) is a stream that ended, as a clean end is
  }

  /** Pass on the frame line of a finished event, except the hello of a reconnect, which the caller already has. */
  private accept(event: FinishedEvent | null, skipHello: boolean) {
    if (event === null) return;
    if (event.hello && skipHello) return;
    this.noteSeen(event.frame);
    this.input.write(event.frame + "\n");
    for (const notice of this.notices.splice(0)) this.input.write(notice + "\n");
  }

  private async reconnect() {
    if (this.closed) return;
    let release!: () => void;
    let fail!: (e: Error) => void;
    this.ready = new Promise<void>((res, rej) => ((release = res), (fail = rej)));
    this.ready.catch(() => {});
    // a shut ends the loop and falls through to `fail`, so a post waiting for the new session is not left waiting
    for (let attempt = 1; attempt <= this.patience.reconnectAttempts && !this.closed; attempt++) {
      try {
        await this.open(true);
        release();
        await this.resubscribe();
        return;
      } catch {
        await sleep(this.patience.reconnectDelayMs * attempt, undefined, { signal: this.closing.signal }).catch(() => {});
      }
    }
    fail(new Error("the stream could not be reopened"));
    this.finish();
  }

  /** The refusal frame that names a room that could not be resubscribed: `endedRooms()` lists it (#2485). */
  private unresubscribed(room: string): string {
    return JSON.stringify({ v: PROTOCOL_VERSION, type: "refusal", room, rule: "stream.backend", reason: "the room could not be resubscribed after a reconnect" });
  }

  /** Subscribe every remembered room on the new session. A room whose post fails, or whose subscribe the gateway answers
   * with an error, is reported to the caller as a refusal naming it and stays remembered, so the next reconnect tries it
   * again; the rooms after it are still tried (#2485). */
  private async resubscribe() {
    this.resubs.clear(); // an answer lost with the old stream is never coming
    for (const [room, from_seq] of [...this.subs]) {
      const id = `r${++this.rid}`;
      const line = JSON.stringify({ v: PROTOCOL_VERSION, type: "request", id, method: "subscribe", params: { room, from_seq } }) + "\n";
      this.resubs.set(id, room);
      try {
        await this.post(line);
      } catch {
        this.resubs.delete(id);
        if (!this.closed) this.input.write(this.unresubscribed(room) + "\n");
      }
    }
  }

  /** A subscribe is only asked for until the gateway answers it ok; an unsubscribe forgets the room only once the gateway
   * answers it ok (#2484), and then also any subscribe of the room that was still waiting for its answer when the
   * unsubscribe was sent. */
  private noteSent(text: string) {
    for (const f of requestFrames(text)) {
      if (f.method === "subscribe" && typeof f.params?.room === "string") this.asked.set(f.id, { room: f.params.room, fromSeq: f.params.from_seq ?? 0 });
      else if (f.method === "unsubscribe" && typeof f.params?.room === "string") {
        const room: string = f.params.room;
        const before = [...this.asked].filter(([, a]) => a.room === room).map(([id]) => id);
        this.leaving.set(f.id, { room, before });
      }
    }
  }

  private sendFailed(e: Error, id: string | null) {
    if (id !== null) {
      this.asked.delete(id);
      this.leaving.delete(id);
    }
    this.onSendError(e, id);
  }

  /** The answer to a subscribe: an ok one is a room to resubscribe, an error leaves what was there (#2473). A from_seq beyond the head the gateway answers with is the head (#2648). */
  private noteAnswer(f: any) {
    const resubscribed = this.resubs.get(f.id);
    if (resubscribed !== undefined) {
      this.resubs.delete(f.id);
      if (f.ok !== true) this.notices.push(this.unresubscribed(resubscribed));
    }
    const a = this.asked.get(f.id);
    if (a !== undefined) {
      this.asked.delete(f.id);
      if (f.ok === true) {
        const head = f.result?.head;
        this.subs.set(a.room, typeof head === "number" ? Math.min(a.fromSeq, head) : a.fromSeq);
      }
    }
    const l = this.leaving.get(f.id);
    if (l === undefined) return;
    this.leaving.delete(f.id);
    if (f.ok !== true) return;
    this.subs.delete(l.room);
    for (const id of l.before) this.asked.delete(id);
  }

  private noteSeen(frameLine: string) {
    let f: any;
    try {
      f = JSON.parse(frameLine);
    } catch {
      return; // not JSON: the client reports it as an _error frame
    }
    if (f?.type === "response") {
      this.posted.delete(f.id);
      return this.noteAnswer(f);
    }
    if (f?.type !== "message" || !Number.isInteger(f.seq)) return;
    if (this.subs.has(f.room)) this.subs.set(f.room, f.seq);
  }

  /** Wait until a session is open (a reconnect may be under way); the session is closed if it never reopens or was shut. */
  private async awaitOpenSession() {
    try {
      await this.ready;
    } catch {
      throw new Error("the session is closed");
    }
    if (this.closed) throw new Error("the session is closed");
  }

  /** One POST of `text` to `/v1/frames`; the status the server answered. */
  private postOnce(text: string): Promise<number> {
    return new Promise<number>((resolve, reject) => {
      const body = Buffer.from(text, "utf8");
      const { host, port } = this.target;
      const req = httpRequest(
        {
          host,
          port,
          path: "/v1/frames",
          method: "POST",
          headers: { ...this.headers(), "X-Klatch-Session": this.session, "Content-Type": "application/x-ndjson", "Content-Length": body.length },
          signal: this.closing.signal,
        },
        (res) => {
          res.resume();
          res.on("end", () => resolve(res.statusCode ?? 0));
          res.on("error", reject);
        },
      );
      req.setTimeout(this.patience.connectTimeoutMs, () => req.destroy(new Error("the server did not answer the post in time")));
      req.on("error", (e) => reject(this.closed ? new Error("the session was closed before the server answered the post") : e));
      req.end(body);
    });
  }

  /** One POST, retried while the session's inbox is full (429); any other answer than 202 is an error. */
  private async post(text: string): Promise<void> {
    for (let attempt = 0; ; attempt++) {
      await this.awaitOpenSession();
      const status = await this.postOnce(text);
      if (status === 202) {
        const id = requestId(text);
        if (id !== null && !this.closed) this.posted.add(id);
        return;
      }
      if (!this.inboxFullAndWorthARetry(status, attempt)) throw new Error(`the server answered ${status} to a post`);
      await sleep(50);
    }
  }

  private inboxFullAndWorthARetry(status: number, attempt: number): boolean {
    return status === 429 && attempt < 39 && !this.closed;
  }

  private finish() {
    this.input.destroy();
    this.done(0);
  }

  /** Let the queued lines be posted, in order, then end the session. One still unsent after `closeTimeoutMs` is dropped
   * and reported like any failed post (#2472). */
  async drainAndShut() {
    const deadline = setTimeout(() => this.shut(), this.closeTimeoutMs);
    await this.queued;
    clearTimeout(deadline);
    this.shut();
  }

  /** End the session at once: dropping the stream ends it on the server. A reconnect under way is ended too: the abort drops
   * the stream request whether or not it was answered, so no new stream is taken (#2416). */
  shut() {
    if (this.closed) return;
    this.closed = true;
    this.stream = null;
    this.closing.abort(); // destroys the open stream with its request
    this.finish();
  }
}

/** A name, or a member with its token, or neither; never a mix (a TypeError). */

const LOOPBACK_HOSTS = ["127.0.0.1", "::1", "localhost"];
const LOOPBACK_URL_MESSAGE = "the url is http://127.0.0.1:PORT (plain http, loopback only)";

/** The host and port of a plain `http` url to a loopback address, or a TypeError. */
export function loopbackEndpoint(url: string): { host: string; port: number } {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    throw new TypeError(LOOPBACK_URL_MESSAGE);
  }
  const host = parsed.hostname.replace(/^\[|\]$/g, "");
  const plainLoopback = [parsed.protocol === "http:", LOOPBACK_HOSTS.includes(host), parsed.port !== ""];
  if (!plainLoopback.every(Boolean)) throw new TypeError(LOOPBACK_URL_MESSAGE);
  return { host, port: Number(parsed.port) };
}
