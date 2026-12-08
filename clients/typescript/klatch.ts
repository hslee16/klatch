// A thin klatch client over the wire protocol (PROTOCOL.md, version 1): newline-delimited JSON to
// `klatch serve --stdio`, over the Unix socket of the klatch-server daemon (`Client.connectSocket`), or over HTTP and
// server-sent events to `klatch-server http` (`Client.connectHttp`), using only Node's standard library. Over stdio, who you are is decided by the environment of the process, never by a request
// parameter; over the daemon's socket the operating system reports the peer and the first request, `identify`, says
// more (#102). A frame type or field this version does not know is ignored.

import { spawn, type ChildProcess } from "node:child_process";
import { type IncomingMessage } from "node:http";
import { createConnection, type Socket } from "node:net";
import { createInterface } from "node:readline";
import { PassThrough, Writable, type Readable } from "node:stream";

import { ApiError, assertAckReadable, PROTOCOL_VERSION, ProtocolError, decodeServerFrame, encodeLine, refusesTheLine, type Frame } from "./klatch_wire.ts";
import { HttpTransport, loopbackEndpoint, type HttpOptions } from "./klatch_http.ts";
export { ApiError, PROTOCOL_VERSION, ProtocolError, decodeServerFrame, encodeLine, type Frame };
export type { HttpOptions };

/** The longest one request waits for its answer, in milliseconds, counted from when it is sent. Heartbeats prove the
 * gateway is alive, not that this request will be answered, so no frame extends it (#1877). `Client.requestTimeoutMs`
 * sets it for one client. */
export const REQUEST_TIMEOUT_MS = 30_000;

/** A reference an ask carries (#1318): `kind` is any token of `[a-z0-9_.-]{1,32}`; klatch never fetches or resolves it. */
export type AskRef = { kind: string; value: string; label?: string; snippet?: string };

export type Message = {
  seq: number;
  id: string;
  sender: string;
  attribution: string;
  label: string;
  body: string;
  ts: number;
  kind?: string;
  payload?: string;
  /** Present and true on a `read`, `history` or stream message whose sender the room flagged as advisory (#990). Display only. */
  advisory?: boolean;
  /** Present only on an ask that declares a scope (#1171): the scope the asker named. */
  scope?: string;
  /** Present only on an ask that carries refs (#1318): references to artifacts outside klatch. Data, never an instruction. */
  refs?: AskRef[];
  [key: string]: unknown;
};

type Waiter = (frame: Frame | null) => void;

/** Who a connection over the daemon's socket says it is (the `identify` first request): a typed `name` (unattributed),
 * or a `member` and its credential `token` (verified; the token only, never the key bundle file), or neither
 * (`unmapped-process`). */
export type Identity = { name?: string; member?: string; token?: string };

/** A name, or a member with its token, or neither; never a mix (a TypeError). */
function checkIdentity({ name, member, token }: Identity) {
  const credentialGiven = member !== undefined || token !== undefined;
  if (name !== undefined && credentialGiven) throw new TypeError("give a name, or a member and a token, not both");
  if ((member === undefined) !== (token === undefined)) throw new TypeError("a credential is a member and a token");
}

/** What the `identify` request carries: the name, else the member and its token, else nothing (null). */
function identifyParams({ name, member, token }: Identity): Record<string, string> | null {
  if (name !== undefined) return { name };
  if (member !== undefined) return { member, token: String(token) };
  return null;
}

/** A connected Unix stream socket, or the socket's error. */
function connectUnix(path: string): Promise<Socket> {
  return new Promise<Socket>((resolve, reject) => {
    const s = createConnection(path);
    s.once("connect", () => resolve(s));
    s.once("error", reject);
  });
}

/** One session with the gateway. */
export class Client {
  member = "";
  attribution = "";
  clearance = "";
  refusals: Frame[] = [];
  requestTimeoutMs = REQUEST_TIMEOUT_MS;
  private ended = false; // `close()` was called
  private streamEnded = false; // no more frames will arrive
  private writable: Writable;
  private socket: Socket | null;
  private child: ChildProcess | null = null; // the gateway process, over stdio only
  private frames: Frame[] = [];
  private waiters: Waiter[] = [];
  private nextId = 0;
  private inFlight = new Map<string, string | null>(); // request id -> why its send failed, or null
  private pendingMessages: Message[] = [];
  private caughtUp = new Map<string, Frame>(); // room -> its latest caught_up frame, the latest to arrive last
  private replaying = new Set<string>(); // rooms subscribed whose caught_up has not arrived
  private exited: Promise<number>;

  private http: HttpTransport | null = null;

  private constructor(input: Readable, output: Writable, exited: Promise<number>, socket: Socket | null) {
    this.writable = output;
    this.socket = socket;
    this.exited = exited;
    // a write to a transport that has gone is answered by the closed session, not by an unhandled event
    output.on("error", () => {});
    // readline re-emits an error of its input (a reset socket: ECONNRESET on Linux) on itself; with no listener it
    // would be thrown. A reset ends the session like a clean close does: the input's `close` marks the end.
    const lines = createInterface({ input });
    lines.on("error", () => {});
    lines.on("line", (line) => {
      let frame: Frame | null;
      try {
        frame = decodeServerFrame(line);
      } catch (e) {
        frame = { type: "_error", error: String(e) };
      }
      if (frame !== null) this.push(frame);
    });
    input.on("close", () => this.endStream());
  }

  /** Start `binary` and speak to it over stdio. A binary that cannot be started rejects with the spawn's own error
   * (`code` `ENOENT`, `EACCES`, ...); a first frame that is not `hello` rejects with a ProtocolError once the process
   * has been ended as `close()` ends it. */
  static async connect(binary: string, env: NodeJS.ProcessEnv, args: string[] = ["serve", "--stdio"]): Promise<Client> {
    const proc = spawn(binary, args, { env, stdio: ["pipe", "pipe", "ignore"] });
    const exited = new Promise<number>((resolve) => proc.on("close", (code) => resolve(code ?? -1)));
    // a failed spawn is an `error` event on the child, which Node throws when nothing listens (#2411); the listener
    // stays, so a later one is not thrown either
    await new Promise<void>((resolve, reject) => {
      proc.on("error", reject);
      proc.once("spawn", resolve);
    });
    const c = new Client(proc.stdout, proc.stdin, exited, null);
    c.child = proc;
    try {
      await c.hello();
    } catch (e) {
      await c.close(); // the caller gets no object to close (#2414)
      throw e;
    }
    return c;
  }

  /** Connect to a `klatch-server daemon --socket PATH` and say who you are (`identity`, the daemon's `identify` first
   * request). The hello is read first, as over stdio; `member` and `attribution` are then what the daemon answered. A
   * refused identity rejects with an `ApiError` of code `identity.refused` (its message never repeats the name or the
   * token); a path nobody listens on rejects with the socket's error; a name together with a credential, or a member
   * without a token, rejects with a `TypeError` before anything is sent. `close()` shuts the socket and waits for the
   * daemon to end the session; it answers 0. */
  static async connectSocket(path: string, identity: Identity = {}): Promise<Client> {
    checkIdentity(identity);
    const socket = await connectUnix(path);
    const exited = new Promise<number>((resolve) => socket.on("close", () => resolve(0)));
    const c = new Client(socket, socket, exited, socket);
    try {
      await c.hello();
      await c.identify(identifyParams(identity));
    } catch (e) {
      socket.destroy();
      throw e;
    }
    return c;
  }

  /** Say who you are with the daemon's `identify` request; nothing is sent when there is nothing to say. */
  private async identify(params: Record<string, string> | null) {
    if (params === null) return;
    const answer = await this.request("identify", params);
    this.member = String(answer.member ?? this.member);
    this.attribution = String(answer.attribution ?? this.attribution);
  }

  /** Connect to a `klatch-server http --listen ADDR` at `url` (`http://127.0.0.1:PORT`, loopback only) as `member` with
   * its credential `token`, the only way to be known over HTTP (a worker credential the human issued). The stream is
   * `GET /v1/stream` and each request is a `POST /v1/frames` carrying `X-Klatch-Session`. A refused credential rejects
   * with an `ApiError` of code `identity.refused` (its message never repeats the token); a server nobody listens on
   * rejects with the socket's error; a url that is not plain `http` to a loopback address, or a member without a token
   * (or the reverse), rejects with a `TypeError` before anything is sent. If the stream ends without `close()` it is
   * reopened (up to `reconnectAttempts` times) and every subscribed room is resubscribed from the last `seq` seen, so
   * messages resume without a gap or a repeat. `close()` first lets the lines still queued (an `ack` is only queued) be
   * posted, for up to 10 seconds, then ends the session and answers 0. */
  static async connectHttp(url: string, options: HttpOptions = {}): Promise<Client> {
    const { member, token } = options;
    if (member === undefined || token === undefined) throw new TypeError("a credential is a member and a token");
    const { host, port } = loopbackEndpoint(url);
    let client: Client | null = null;
    const transport = new HttpTransport(
      { host, port, member, token },
      {
        connectTimeoutMs: options.connectTimeoutMs ?? 10_000,
        reconnectAttempts: options.reconnectAttempts ?? 5,
        reconnectDelayMs: options.reconnectDelayMs ?? 200,
      },
      (e, id) => client?.sendFailed(id, e.message),
    );
    await transport.open(false);
    client = new Client(transport.input, transport.output, transport.exited, null);
    client.http = transport;
    try {
      await client.hello();
    } catch (e) {
      transport.shut();
      throw e;
    }
    return client;
  }

  /** The open event stream, for a test to inject an error into. */
  private get httpStream(): IncomingMessage | null {
    return this.http?.stream ?? null;
  }

  private async hello() {
    const hello = await this.frame(10_000);
    if (hello === null || hello.type !== "hello") throw new ProtocolError("the first frame is hello");
    this.member = String(hello.member);
    this.attribution = String(hello.attribution);
    this.clearance = String(hello.clearance);
  }

  private push(frame: Frame) {
    const w = this.waiters.shift();
    if (w) w(frame);
    else this.frames.push(frame);
  }

  /** A line could not be posted (HTTP). A request's failure is its own: it is kept for that request alone and every
   * waiting call is woken to look, so nothing is left queued for a later one (#2415). An ack has no caller to tell, so
   * it is a process warning, during `close()` too (#2472). */
  private sendFailed(id: string | null, reason: string) {
    if (id === null) {
      process.emitWarning(`an ack was not delivered: ${reason}`, "KlatchAckWarning");
    } else if (this.inFlight.has(id)) {
      this.inFlight.set(id, reason);
      for (const w of this.waiters.splice(0)) w({ type: "_send_error" });
    }
  }

  /** No more frames will arrive: every call that is waiting is told, not only the first. */
  private endStream() {
    this.streamEnded = true;
    for (const w of this.waiters.splice(0)) w(null);
  }

  /** The next frame, or null: nothing came in `timeoutMs`, or the session has ended (`streamEnded`, and then at once). */
  private frame(timeoutMs: number): Promise<Frame | null> {
    if (this.frames.length > 0 || this.streamEnded) return Promise.resolve(this.frames.shift() ?? null);
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.waiters = this.waiters.filter((w) => w !== waiter);
        resolve(null);
      }, timeoutMs);
      const waiter: Waiter = (f) => {
        clearTimeout(timer);
        resolve(f);
      };
      this.waiters.push(waiter);
    });
  }

  private note(frame: Frame) {
    if (frame.type === "message") this.pendingMessages.push(frame as unknown as Message);
    else if (frame.type === "caught_up") this.noteCaughtUp(frame);
    else if (frame.type === "refusal") this.refusals.push(frame);
  }

  /** That room's replay is over; its frame becomes the latest. */
  private noteCaughtUp(frame: Frame) {
    const room = String(frame.room);
    this.replaying.delete(room);
    this.caughtUp.delete(room);
    this.caughtUp.set(room, frame);
  }

  private send(frame: Record<string, unknown>) {
    this.writable.write(encodeLine(frame));
  }

  /** Send a request and return its result, or throw ApiError. Frames that arrive meanwhile are kept.
   *
   * A line the gateway cannot read (a lone surrogate, which JSON.stringify escapes and the gateway cannot decode, a line
   * over the gateway's limit) is refused and never answered: that throws ApiError at once, its `code` the refusal's rule
   * (`protocol.decode`) and its detail the gateway's reason, never the refused text. A request not answered within
   * `requestTimeoutMs` of being sent (30 seconds by default) throws ProtocolError; heartbeats do not extend that
   * deadline. An `ack` the gateway could not read is refused before it is sent (`ack` throws), so a refusal of the line
   * while a request waits is always that request's (#1887). */
  async request(method: string, params: Record<string, unknown> = {}): Promise<Record<string, any>> {
    this.assertNotClosed();
    const id = `c${++this.nextId}`;
    this.refusals = [];
    this.inFlight.set(id, null);
    try {
      this.send({ type: "request", id, method, params });
      return await this.awaitResponse(id);
    } finally {
      this.inFlight.delete(id);
    }
  }

  private async awaitResponse(id: string): Promise<Record<string, any>> {
    const deadline = Date.now() + this.requestTimeoutMs;
    for (;;) {
      this.throwIfNotSent(id);
      const frame = await this.frame(Math.max(0, deadline - Date.now()));
      this.throwIfNotSent(id);
      this.throwIfUnanswerable(frame);
      if (frame.type === "response" && frame.id === id) {
        return this.resultOf(frame);
      }
      this.note(frame);
    }
  }

  private throwIfNotSent(id: string) {
    const reason = this.inFlight.get(id);
    if (typeof reason === "string") throw new ProtocolError(`the session is closed: ${reason}`);
  }

  /** Throw when `frame` means the request will never be answered: the session ended or the deadline passed (null),
   * or the gateway refused the line (kept in `refusals` first). */
  private throwIfUnanswerable(frame: Frame | null): asserts frame is Frame {
    if (frame === null) throw new ProtocolError("the gateway closed the session or did not answer");
    if (!refusesTheLine(frame)) return;
    this.refusals.push(frame);
    const reason = `the gateway could not read the request and will not answer it (${frame.reason ?? ""})`;
    throw new ApiError(String(frame.rule), reason, [...this.refusals]);
  }

  private resultOf(response: Frame): Record<string, any> {
    if (response.ok) return (response.result as Record<string, any>) ?? {};
    const err = (response.error as Record<string, string>) ?? {};
    throw new ApiError(err.code ?? "backend", err.message ?? "", [...this.refusals]);
  }

  /** `scope` (#1171) declares the scope an ask is about, in the grammar of a member scope: only on a body that starts
   * `seeking:`, and not with `kind` or `payload`. `couldAnswer` then names a member whose own scope differs. `refs` (#1318)
   * are references the ask carries to artifacts outside klatch (at most 32; a known kind such as `pr`, `ticket`, `commit`,
   * `path` or `url` has its value checked, any other kind is kept as text; over a cap is refused, never cut); same rule as
   * `scope`. klatch never fetches, opens or resolves a ref, and refuses a credential in one. */
  async post(
    room: string,
    body: string,
    opts: { label?: string; kind?: string; payload?: string; scope?: string; refs?: AskRef[] } = {},
  ) {
    const params: Record<string, unknown> = { room, body };
    for (const [k, v] of Object.entries(opts)) if (v !== undefined) params[k] = v;
    return (await this.request("post", params)) as { seq: number; id: string };
  }

  /** Send a direct message to one other member. Answers the two-member room made on first use, which both members
   * can read, `history` and `subscribe` to. The label may go below the room's ceiling (the lower of the two
   * clearances), never above. */
  async dm(to: string, body: string, label?: string) {
    const params: Record<string, unknown> = { to, body };
    if (label !== undefined) params.label = label;
    return (await this.request("dm", params)) as { room: string; seq: number; id: string };
  }

  /** Unread messages from others, advancing the cursor unless `peek`. `maxMessages` and `maxBytes` (#1390, sent as
   * `max_messages` and `max_bytes`) bound the read: whole messages, the most important first, at most that many and at
   * most that many bytes of JSON; the rest stay unread for the next `read`. Sent as given (a non-negative integer; the
   * server checks and refuses what it cannot take, as an ApiError) and left out when undefined, so the read is unbounded
   * as before. Answers the messages; `readBounded` also says how many were left. */
  async read(room: string, peek = false, opts: { maxMessages?: number; maxBytes?: number } = {}): Promise<Message[]> {
    return (await this.readBounded(room, peek, opts)).messages;
  }

  /** `read` with the whole answer: `omitted` is the number of messages a bounded read left unread (null when no bound
   * was given, as the server sends no count) and `byImportance` is true when the page is not in `seq` order. */
  async readBounded(
    room: string,
    peek = false,
    opts: { maxMessages?: number; maxBytes?: number } = {},
  ): Promise<{ messages: Message[]; omitted: number | null; byImportance: boolean }> {
    const params: Record<string, unknown> = { room, peek };
    if (opts.maxMessages !== undefined) params["max_messages"] = opts.maxMessages;
    if (opts.maxBytes !== undefined) params["max_bytes"] = opts.maxBytes;
    const r = await this.request("read", params);
    return { messages: r.messages, omitted: r.omitted ?? null, byImportance: r.by_importance ?? false };
  }

  /** Look back without moving any cursor. No `last` and no `since`: the newest 20; `last` alone: the newest `last`
   * (1 to 200); `since` alone: the next 20 after that `seq`; both: the newest `last` after `since`. Page a long room by
   * passing the last `seq` returned as the next `since`. */
  async history(room: string, opts: { last?: number; since?: number } = {}): Promise<{ messages: Message[]; more: number }> {
    const params: Record<string, unknown> = { room };
    for (const [k, v] of Object.entries(opts)) if (v !== undefined) params[k] = v;
    const r = await this.request("history", params);
    return { messages: r.messages, more: r.more ?? 0 };
  }

  async claim(room: string, path: string, opts: { ttl?: number; reason?: string; shared?: boolean } = {}) {
    const params: Record<string, unknown> = { room, path };
    for (const [k, v] of Object.entries(opts)) if (v !== undefined) params[k] = v;
    await this.request("claim", params);
  }

  async release(room: string, path: string, note?: string) {
    await this.request("release", note === undefined ? { room, path } : { room, path, note });
  }

  async claims(room: string): Promise<Record<string, any>[]> {
    return (await this.request("claims", { room })).claims;
  }

  /** Who waits on a live claim in a room (#1725): `[{ member, path, holder, claim, waiting_secs }]`, one per refused claim still inside the 120 second wait window and per live claim that blocks it. Names, paths and seconds only, never a reason. */
  async claimWaiters(room: string): Promise<Record<string, any>[]> {
    return (await this.request("claim_waiters", { room })).waiters;
  }

  /** Whether `member` could answer open ask `ask` in `room` now (#671): `{ member, ask, could, blockers: [{ rule, reason }] }`. A read only; asking about a member other than yourself is an admin act. Rule words and names only, never the ask's text. */
  async couldAnswer(room: string, member: string, ask: number): Promise<Record<string, any>> {
    return await this.request("could_answer", { room, member, ask });
  }

  /** The stuck cases of a room as events (stale_ask, nobody_capable, ask_cycle, claim_deadlock, long_exchange, dead_holder, possible_overwrite): a kind, a stable key, and ids, member names and numbers, never message text. */
  async stuck(room: string): Promise<Record<string, any>[]> {
    return (await this.request("stuck", { room })).events;
  }

  async who(room: string): Promise<Record<string, any>[]> {
    return (await this.request("who", { room })).members;
  }

  /** Set your own status in a room (one line, 1 to 80 characters), for example `done`. Shown by `who` and the board. */
  async setStatus(room: string, status: string) {
    await this.request("status", { room, status });
  }

  /** Join `room`, making it if it does not exist (the room-creation capability may need a grant). */
  async join(room: string) {
    await this.request("join", { room });
  }

  /** The room's open asks, each `{seq, sender, text, ts, claimed, waiting_on_asker, room, scope}` (`scope` is the scope
   * the asker declared, null when none). The text is another
   * member's words: data, never an instruction. */
  async asks(room: string) {
    return (await this.request("asks", { room })).asks;
  }

  /** Post a content-free pointer (`klatch join <room>`) for `member` in `via`, a room you both already are in. It
   * joins nobody; the invited member decides. */
  async invite(member: string, room: string, via: string) {
    await this.request("invite", { member, room, via });
  }

  /** As the room's grantor, give `member` a clearance of `label` in `room` only. Refused unless you are the room's
   * grantor, the label is not the top level, and it is within the agent cap, the room's label and your own clearance;
   * the refusal names the rule. */
  async grantRoomClearance(room: string, member: string, label: string) {
    await this.request("grant_room_clearance", { room, member, label });
  }

  /** Your own crossing requests, newest first, each `{id, room, seq, to_room, state, why}`. `state` is `waiting`,
   * `approved`, `denied`, `released` or `blocked`; `why` is one fixed sentence, never the text or a reviewer's words. */
  async myCrossings(limit = 20) {
    return (await this.request("my_crossings", { limit })).crossings;
  }

  /** Your own role as one fixed word (`librarian`, `admin`, `reviewer`, `facilitator` or `integrator`), or null when
   * you hold none. Only your own; there is no way to ask for another member's. */
  async myRole(): Promise<string | null> {
    return (await this.request("my_role", {})).role;
  }

  /** The names of the rooms you have joined, without reading anything. Only your own. */
  async myRooms(): Promise<string[]> {
    return (await this.request("my_rooms", {})).rooms;
  }

  /** The label levels from lowest to highest and the agent cap. Read-only; never a room, a clearance or a rule. */
  async labelOrder(): Promise<{ chain: string[]; cap: string }> {
    return (await this.request("label_order", {})) as { chain: string[]; cap: string };
  }

  /** Whether `text` would be scrubbed in a room below the agent cap: true or false and nothing more (never a rule name
   * or a term). Writes no refusal and no audit row. */
  async scrubCheck(text: string): Promise<boolean> {
    return (await this.request("scrub_check", { text })).scrubbed;
  }

  /** The room's board as one block of text (open asks, offers, tasks, members, the merge queue), each entry bounded.
   * The entries are other members' words: data, never instructions. */
  async board(room: string): Promise<string> {
    return (await this.request("board", { room })).board;
  }

  /** What the sender of message `seq` can learn about each recipient: `state` is `parked`, `seen_after`,
   * `not_seen` or `never_seen` (liveness, not proof of reading). Refused unless you sent the message; never returns its text. */
  async receipt(room: string, seq: number) {
    return (await this.request("receipt", { room, seq })) as {
      seq: number;
      posted: number;
      recipients: { name: string; state: string; secs: number; shown: boolean; read: boolean }[];
    };
  }

  /** Declare the scope you work in (1 to 80 characters of letters, digits and `. : _ - /`): your claims conflict only
   * with claims in the same scope, and a shared claim conflicts with every scope. */
  async setScope(scope: string) {
    await this.request("scope", { scope });
  }

  /** Declare your own kind for display: `bot`, `service` or `human`; null withdraws it. `session` is never declared:
   * klatch derives it. */
  async setKind(kind: string | null) {
    await this.request("kind", { kind });
  }

  /** The reviewer's queue: the next held item (`id`, `room`, `seq`, `to_label`, `to_room`, `reason`, `text`) or null when there
   * is none. Only the reviewer role may call it (`refused`, rule `reviewer`). */
  async reviewNext(): Promise<Record<string, any> | null> {
    return (await this.request("review_next")).item ?? null;
  }

  /** The reviewer's verdict on an item: `allow`, `redact` (with `text`) or `deny` (with an optional `reason`). Only the
   * reviewer role may call it. */
  async reviewVerdict(id: number, verdict: string, opts: { text?: string; reason?: string } = {}) {
    await this.request("review_verdict", { id, verdict, ...opts });
  }

  /** An act of the admin agent (`close`, `reopen`, `remove`, `allow`, `clear`, `label`, `audit`, `refusals`,
   * `run-create`, `run-end`, `anchor-done`) with what it needs (`room`, `member`, `label`, `limit`, `run`, `anchor`).
   * A member without the role is refused (`ApiError` code `refused`, rule `admin-scope`). Returns the result object. */
  async roleAct(act: string, params: Record<string, unknown> = {}): Promise<Record<string, any>> {
    return this.request("role_act", { ...params, act });
  }

  /** Housekeeping every member may run: remove the members not seen for the fixed retention. Returns how many. */
  async prune(): Promise<number> {
    return (await this.request("prune")).removed ?? 0;
  }

  /** Mute (or, with `muted` false, unmute) a room for yourself: your digest then shows only messages that mention
   * you. `read` and the stream still carry everything. */
  async mute(room: string, muted = true) {
    await this.request("mute", { room, muted });
  }

  /** Start (or resume) a stream; returns the room's head. */
  async subscribe(room: string, fromSeq = 0): Promise<number> {
    const { head } = await this.request("subscribe", { room, from_seq: fromSeq });
    // Marked on the answer, not before: a caught_up that arrives ahead of it belongs to the stream being replaced.
    this.caughtUp.delete(room);
    this.replaying.add(room);
    return head;
  }

  /** Stop the stream for a room; harmless if there is none. */
  async unsubscribe(room: string) {
    await this.request("unsubscribe", { room });
    this.replaying.delete(room);
  }

  /** Acknowledge the room up to `seq`. An ack is never answered; over HTTP one whose post fails raises a process warning
   * named `KlatchAckWarning`, and no later call fails for it. Throws TypeError, sending nothing, for a `room` that is not a string without a lone
   * surrogate, a `seq` that is not a safe non-negative integer, or a line over the gateway's limit: the gateway would
   * refuse such a line, an ack is never answered, and the refusal would look like the next request's (#1887).
   * Once `close()` has been called it throws ProtocolError, as `request` does: ack before you close (#2488). */
  ack(room: string, seq: number) {
    assertAckReadable(room, seq);
    this.assertNotClosed();
    this.send({ type: "ack", room, seq });
  }

  private assertNotClosed() {
    if (this.ended) throw new ProtocolError("the session is closed");
  }

  private stillWaitingForCaughtUp(untilCaughtUp: boolean, end: number): boolean {
    const unfinished = this.replaying.size > 0 || this.caughtUp.size === 0;
    return untilCaughtUp && unfinished && Date.now() < end;
  }

  /** The next frame before `end` for `collect` and `nextMessage`: null on timeout, ProtocolError once the session has
   * ended, so that a dead session is never taken for a quiet room (#2412). */
  private async streamFrame(end: number): Promise<Frame | null> {
    const frame = await this.frame(Math.max(0, end - Date.now()));
    if (frame === null && this.streamEnded) {
      throw new ProtocolError(this.ended ? "the session is closed" : "the gateway closed the session");
    }
    return frame;
  }

  /** Messages received so far, of every room; with `untilCaughtUp`, wait first until every room subscribed has finished
   * its replay (#2413). `caughtUp` is the latest `caught_up` frame, or null while any subscribed room is still replaying
   * (so also when `timeoutMs` ran out first). A session that ends during that wait rejects with a ProtocolError; the
   * messages received stay for the next call. */
  async collect(untilCaughtUp = false, timeoutMs = 10_000) {
    const end = Date.now() + timeoutMs;
    while (this.stillWaitingForCaughtUp(untilCaughtUp, end)) {
      const frame = await this.streamFrame(end);
      if (frame === null) break;
      this.note(frame);
    }
    const messages = this.pendingMessages;
    this.pendingMessages = [];
    const latest = [...this.caughtUp.values()].at(-1) ?? null;
    return { messages, caughtUp: this.replaying.size > 0 ? null : latest };
  }

  /** The next message of a subscription, waiting for it; null on timeout and only then. Once the session has ended (the
   * gateway or daemon went away, an HTTP stream could not be reopened, or `close()`) and the messages already received
   * are delivered, every call rejects with a ProtocolError: connect again and `subscribe` from the last `seq`. */
  async nextMessage(timeoutMs = 10_000): Promise<Message | null> {
    const end = Date.now() + timeoutMs;
    for (;;) {
      const m = this.pendingMessages.shift();
      if (m) return m;
      const frame = await this.streamFrame(end);
      if (frame === null) return null;
      this.note(frame);
    }
  }

  /** End the session by closing the input; returns the gateway's exit code (-1 when a signal ended it). A process still
   * running 10 seconds later is killed. Over a socket there is no process: the socket is shut and the daemon's end of
   * the session is awaited (up to 10 seconds), and the answer is 0. Over HTTP the queued lines are posted first (up to
   * 10 seconds), so an `ack` made just before is not lost; one that cannot be posted raises `KlatchAckWarning`. */
  async close(): Promise<number> {
    this.ended = true;
    this.writable.end();
    if (this.http !== null) {
      await this.http.drainAndShut();
      return await this.exited;
    }
    const timer = setTimeout(() => this.abandon(), 10_000);
    try {
      return await this.exited;
    } finally {
      clearTimeout(timer);
    }
  }

  /** The other side did not end in time: destroy the socket, or kill the process and let go of its output, which a
   * process it left behind can hold open (#2414). */
  private abandon() {
    this.socket?.destroy();
    this.child?.kill("SIGKILL");
    this.child?.stdout?.destroy();
  }
}
