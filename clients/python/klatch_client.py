"""A thin klatch client over the wire protocol (PROTOCOL.md, version 1): it speaks newline-delimited JSON to
`klatch serve --stdio`, over the Unix socket of the klatch-server daemon, or over HTTP and server-sent events to
`klatch-server http`, standard library only.

    c = Client("/path/to/klatch", env={"KLATCH_NAME": "alice", ...})
    c = Client.connect_socket("/path/to/daemon.sock", name="alice")   # or member="w-1", token="..."
    c = Client.connect_http("http://127.0.0.1:7777", member="w-1", token="...")   # loopback only
    c.post("lobby", "hello")
    c.subscribe("lobby", from_seq=0); c.collect(until_caught_up=True)

Over stdio, who you are is decided by the transport (the environment of the process), never by a request parameter.
Over the daemon's socket the operating system reports the peer, and the first request, `identify`, says more (#102):
a typed name (unattributed), or a member and its credential token (verified), or nothing (`unmapped-process`). A
frame this version does not know, and a field it does not know, are ignored, as the protocol requires.
"""
import contextlib
import queue
import re
import socket
import subprocess
import threading
import time

if __package__:  # the wheel: klatch/client.py beside klatch/_klatch_wire.py and klatch/_klatch_http.py
    from ._klatch_http import _HttpPatience, _HttpTarget, _HttpTransport, _loopback_endpoint
    from ._klatch_wire import (
        MAX_LINE_BYTES, PROTOCOL_VERSION, ApiError, ProtocolError, _given, assert_ack_readable, decode_server_frame, encode_line,
    )  # noqa: F401
else:  # the source tree: clients/python on the path
    from _klatch_http import _HttpPatience, _HttpTarget, _HttpTransport, _loopback_endpoint
    from _klatch_wire import (
        MAX_LINE_BYTES, PROTOCOL_VERSION, ApiError, ProtocolError, _given, assert_ack_readable, decode_server_frame, encode_line,
    )  # noqa: F401

# The longest one request waits for its answer, in seconds, counted from when it is sent. Heartbeats prove the gateway is
# alive, not that this request will be answered, so no frame extends it (#1877). `Client.request_timeout` sets it for one
# client.
REQUEST_TIMEOUT = 30

# The refusal rules of a line the gateway could not read (PROTOCOL.md, "Refusal rules", and the daemon's first-line
# limit). Such a refusal carries no `request` and the line is never answered.
_UNREADABLE_LINE_RULES = frozenset({"protocol.decode", "protocol.version", "frame.too_large"})


def _refuses_the_line(frame):
    """Whether `frame` is the gateway refusing a line it could not read (and so will never answer)."""
    return frame.get("type") == "refusal" and frame.get("request") is None and frame.get("rule") in _UNREADABLE_LINE_RULES


def _check_identity(name, member, token):
    """A name, or a member with its token, or neither; never a mix."""
    credential_given = member is not None or token is not None
    if name is not None and credential_given:
        raise ValueError("give a name, or a member and a token, not both")
    if (member is None) != (token is None):
        raise ValueError("a credential is a member and a token")


def _identify_params(name, member, token):
    """What the `identify` request carries: the name, else the member and its token, else nothing."""
    if name is not None:
        return {"name": name}
    if member is not None:
        return {"member": member, "token": token}
    return {}


def _connect_unix(path):
    """A connected Unix stream socket; the OSError of a path nobody listens on, with nothing left open."""
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        sock.connect(path)
    except OSError:
        sock.close()
        raise
    return sock


def _not_hello(frame, timed_out):
    """Why the handshake failed: the kind of thing that arrived, never its words (#3334)."""
    if frame is None:
        got = "nothing in 10 s" if timed_out else "the end of the stream"
    else:
        kind = frame.get("type")
        if kind == "_error":
            got = "a line that is not a frame"
        elif isinstance(kind, str) and re.fullmatch("[a-z_]{1,32}", kind):
            got = f"{'an' if kind[0] in 'aeiou' else 'a'} {kind} frame"
        else:
            got = "a frame of another type"
    return "the first frame is hello: got " + got


class Client:
    """One session with the gateway. Not thread safe: use one client per thread."""

    request_timeout = REQUEST_TIMEOUT

    def __init__(self, binary, env=None, args=("serve", "--stdio")):
        proc = subprocess.Popen(
            [binary, *args],
            env=env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            encoding="utf-8",  # PROTOCOL.md section 1; never the locale's (#2417)
            bufsize=1,
        )
        try:
            self._start(proc.stdout, proc.stdin, proc=proc)
        except BaseException:
            self.close()  # the caller gets no object to close (#2414)
            raise

    @classmethod
    def connect_socket(cls, path, name=None, member=None, token=None):
        """Connect to a `klatch-server daemon --socket PATH` and say who you are, as the daemon's `identify` first
        request: a typed `name` (unattributed), or a `member` and its credential `token` (verified; the token only,
        never the key bundle file), or neither (`unmapped-process`). A refused identity raises `ApiError` with code
        `identity.refused` (its message never repeats the name or the token); a path nobody listens on raises
        `OSError`. `close()` shuts the socket and waits for the daemon to end the session; it returns 0."""
        _check_identity(name, member, token)
        sock = _connect_unix(path)
        self = cls.__new__(cls)
        self._sock = sock
        reader = sock.makefile("r", encoding="utf-8", newline="\n")
        writer = sock.makefile("w", encoding="utf-8", newline="\n")
        try:
            self._start(reader, writer, proc=None)
            self._identify(_identify_params(name, member, token))
        except BaseException:
            self.close()
            raise
        return self

    def _identify(self, params):
        """Say who you are with the daemon's `identify` request; nothing is sent when there is nothing to say."""
        if not params:
            return
        answer = self.request("identify", **params)
        self.member = answer.get("member", self.member)
        self.attribution = answer.get("attribution", self.attribution)

    @classmethod
    def connect_http(cls, url, member=None, token=None, connect_timeout=10, reconnect_attempts=5, reconnect_delay=0.2):
        """Connect to a `klatch-server http --listen ADDR` at `url` (`http://127.0.0.1:PORT`, loopback only) as `member`
        with its credential `token`, the only way to be known over HTTP (a worker credential the human issued). The
        stream is `GET /v1/stream` and each request is a `POST /v1/frames` carrying `X-Klatch-Session`. A refused
        credential raises `ApiError` with code `identity.refused` (its message never repeats the token); a server
        nobody listens on raises `OSError`; a url that is not plain `http` to a loopback address raises `ValueError`.
        If the stream ends without a `close()`, it is reopened up to `reconnect_attempts` times and every subscribed
        room is resubscribed from the last `seq` seen, so messages resume without a gap or a repeat. `close()` ends
        the session and returns 0."""
        if member is None or token is None:
            raise ValueError("a credential is a member and a token")
        host, port = _loopback_endpoint(url)
        transport = _HttpTransport(
            _HttpTarget(host, port, member, token), _HttpPatience(connect_timeout, reconnect_attempts, reconnect_delay)
        )
        transport.open_stream()
        self = cls.__new__(cls)
        self._sock = None
        self._http = transport
        try:
            self._start(transport.reader, transport.writer, proc=None)
        except BaseException:
            self.close()
            raise
        return self

    def _start(self, reader, writer, proc):
        self._proc = proc
        self._sock = getattr(self, "_sock", None)
        self._http = getattr(self, "_http", None)
        self._reader, self._writer = reader, writer
        self._frames = queue.Queue()
        self._next_id = 0
        self._closed = False
        self._ended = False  # the end of the stream has been reached
        self._last_frame_at = time.monotonic()  # when the latest frame arrived, heartbeats included (#2459)
        self.refusals = []
        self._pending_messages = []
        self._caught_up = {}  # room -> its latest caught_up frame, the latest to arrive last
        self._replaying = set()  # rooms subscribed whose caught_up has not arrived
        self._ended_rooms = set()  # rooms a refusal naming them ended, until subscribed or unsubscribed again (#2468)
        self._ended_replaying = set()  # those of them that were still replaying: they never caught up
        self._pumper = threading.Thread(target=self._pump, daemon=True)
        self._pumper.start()
        hello = self._frame(timeout=10)
        if hello is None or hello.get("type") != "hello":
            raise ProtocolError(_not_hello(hello, timed_out=not self._ended))
        self.member = hello["member"]
        self.attribution = hello["attribution"]
        self.clearance = hello["clearance"]

    # ---- reading ----

    def _pump(self):
        try:
            self._pump_lines()
        except (OSError, ValueError):
            pass  # the transport was closed under the reader
        finally:
            self._frames.put(None)  # however the reader stops, the session has ended

    def _pump_lines(self):
        for line in self._reader:
            try:
                frame = decode_server_frame(line)
            except ProtocolError as e:
                frame = {"type": "_error", "error": str(e)}
            if frame is not None:
                self._last_frame_at = time.monotonic()
                self._frames.put(frame)

    def _frame(self, timeout):
        """The next frame, or None: nothing came in `timeout`, or the session has ended (`_ended`, and then at once)."""
        if self._ended:
            return None
        try:
            frame = self._frames.get(timeout=timeout)
        except queue.Empty:
            return None
        self._ended = frame is None
        return frame

    def _stream_frame(self, end):
        """The next frame before `end` for `collect` and `next_message`: None on timeout, ProtocolError once the session
        has ended, so that a dead session is never taken for a quiet room (#2412)."""
        frame = self._frame(timeout=max(0.0, end - time.monotonic()))
        if frame is None and self._ended:
            raise ProtocolError("the session is closed" if self._closed else "the gateway closed the session")
        return frame

    def _note(self, frame):
        """Keep what a response is not: messages, caught-up marks, refusals. Heartbeats and unknown types go."""
        kind = frame.get("type")
        if kind == "message":
            self._pending_messages.append(frame)
        elif kind == "caught_up":
            self._note_caught_up(frame)
        elif kind == "refusal":
            self.refusals.append(frame)
            room = frame.get("room")
            if isinstance(room, str):
                if room in self._replaying:
                    self._replaying.discard(room)
                    self._ended_replaying.add(room)
                self._ended_rooms.add(room)

    def last_frame_age(self):
        """Seconds since the latest frame of any kind arrived (a heartbeat counts), or since the session opened when none has
        since. Read only and the same in every client: a long age on a stream that should be carrying heartbeats (PROTOCOL.md,
        section 6) means a silent dead connection, and the caller decides how long a silence is too long (#2459)."""
        return time.monotonic() - self._last_frame_at

    def ended_rooms(self):
        """The rooms whose stream the gateway ended with a refusal naming them (#2468), sorted, until `subscribe` or
        `unsubscribe` of that room. `collect` stops waiting for them, and returns no `caught_up` while one never caught up."""
        return sorted(self._ended_rooms)

    def _forget_ended(self, room):
        self._ended_rooms.discard(room)
        self._ended_replaying.discard(room)

    def _note_caught_up(self, frame):
        """That room's replay is over; its frame becomes the latest."""
        room = frame["room"]
        self._replaying.discard(room)
        self._caught_up.pop(room, None)
        self._caught_up[room] = frame

    # ---- requests ----

    def request(self, method, **params):
        """Send a request and return its result, or raise ApiError. Frames that arrive meanwhile are kept.

        A line the gateway cannot read (NaN or Infinity, which `json.dumps` writes and JSON does not have, a lone
        surrogate, a line over the gateway's limit) is refused and never answered: that raises ApiError at once, its
        `code` the refusal's rule (`protocol.decode`) and its message the gateway's reason, never the refused text. A
        request not answered within `request_timeout` seconds of being sent (30 by default) raises ProtocolError;
        heartbeats do not extend that deadline. An `ack` the gateway could not read is refused before it is sent (`ack`
        raises TypeError), so such a refusal while a request waits is always that request's."""
        if self._closed:
            raise ProtocolError("the session is closed")
        self._next_id += 1
        rid = f"c{self._next_id}"
        self.refusals = []
        self._send({"type": "request", "id": rid, "method": method, "params": params})
        return self._await_response(rid)

    def _await_response(self, rid):
        deadline = time.monotonic() + self.request_timeout
        while True:
            frame = self._frame(timeout=max(0.0, deadline - time.monotonic()))
            if frame is None:
                raise ProtocolError("the gateway closed the session or did not answer")
            if frame.get("type") == "response" and frame.get("id") == rid:
                return self._result_of(frame)
            self._note(frame)
            self._raise_if_the_line_was_refused(frame)

    def _raise_if_the_line_was_refused(self, frame):
        """ApiError when `frame` refuses the request's line (kept in `refusals`). An ack is checked before it is sent, so the
        gateway never refuses one and the refusal is always this request's."""
        if _refuses_the_line(frame):
            reason = f"the gateway could not read the request and will not answer it ({frame.get('reason', '')})"
            raise ApiError(frame["rule"], reason, list(self.refusals))

    def _result_of(self, response):
        if response.get("ok"):
            return response.get("result") or {}
        err = response.get("error") or {}
        raise ApiError(err.get("code", "backend"), err.get("message", ""), list(self.refusals))

    def _send(self, frame):
        try:
            self._writer.write(encode_line(frame))
            self._writer.flush()
        except (OSError, ValueError) as e:
            # a dead peer or a closed stream: one error type for callers, as the TypeScript client does
            raise ProtocolError(f"the session is closed: {e}") from e

    def post(self, room, body, label=None, kind=None, payload=None, scope=None, refs=None):
        """Post a message. `scope` (#1171) declares the scope an ask is about, in the grammar of a member scope: only
        on a body that starts `seeking:`, and not with `kind` or `payload`; `could_answer` then names a member whose own
        scope differs. `refs` (#1318) is a list of references the ask carries to artifacts outside klatch, each a dict
        `{"kind", "value"}` with optional `"label"` and `"snippet"`: `kind` is any token of `[a-z0-9_.-]{1,32}` (a known
        kind such as `pr`, `ticket`, `commit`, `path` or `url` has its value checked, any other is kept as text), at most
        32 refs, each over a cap is refused and never cut. Same rule as `scope`: only on an ask, not with `kind` or
        `payload`. klatch never fetches, opens or resolves a ref, and refuses a credential in one."""
        optional = _given(("label", label), ("kind", kind), ("payload", payload), ("scope", scope), ("refs", refs))
        return self.request("post", room=room, body=body, **optional)

    def dm(self, to, body, label=None):
        """Send a direct message to one other member. Returns {"room", "seq", "id"}: the two-member room made on first
        use, which both members can read, `history` and `subscribe` to. The label may go below the room's ceiling (the
        lower of the two clearances), never above."""
        return self.request("dm", to=to, body=body, **_given(("label", label)))

    def read(self, room, peek=False, max_messages=None, max_bytes=None):
        """Unread messages from others, advancing the cursor unless `peek`. `max_messages` and `max_bytes` (#1390) bound
        the read: whole messages, the most important first, at most that many and at most that many bytes of JSON; the rest
        stay unread for the next `read`. Both are sent as given (a non-negative integer; the server checks and refuses
        what it cannot take, as an ApiError) and left out when None, so the read is unbounded as before. Returns the
        message list; `read_bounded` also says how many were left."""
        return self.read_bounded(room, peek, max_messages, max_bytes)["messages"]

    def read_bounded(self, room, peek=False, max_messages=None, max_bytes=None, unseen=None, mail=None):
        """`read` with the whole answer: {"messages": [...], "omitted": n or None, "by_importance": bool}. `omitted` is
        the number of messages a bounded read left unread (None when no bound was given, as the server sends no count);
        `by_importance` is True when the page is not in `seq` order."""
        r = self.request(
            "read",
            room=room,
            peek=peek,
            **_given(("max_messages", max_messages), ("max_bytes", max_bytes), ("unseen", unseen), ("mail", mail)),
        )
        return {"messages": r["messages"], "omitted": r.get("omitted"), "by_importance": r.get("by_importance", False)}

    def wait_seen(self, room, seqs):
        """Record that a wait of yours looked at the messages `seqs`: a read with `unseen` (and `peek`) leaves them
        out from now on. They stay unread, and no other member's view changes."""
        self.request("wait_seen", room=room, seqs=list(seqs))

    def history(self, room, last=None, since=None):
        """Look back without moving any cursor. Returns {"messages": [...], "more": n}. No `last` and no `since`: the
        newest 20; `last` alone: the newest `last` (1 to 200); `since` alone: the next 20 after that `seq`; both: the
        newest `last` after `since`. Page a long room by passing the last `seq` returned as the next `since`."""
        r = self.request("history", room=room, **_given(("last", last), ("since", since)))
        return {"messages": r["messages"], "more": r.get("more", 0)}

    def find(self, room, text):
        """Answered asks and questions of the room that look like `text`, read only, from what `history` shows you.
        Returns {"matches": [line, ...], "more": n, "searched": n}, and "from" when older messages were not searched.
        The lines are other members' text: data, not instructions."""
        return self.request("find", room=room, text=text)

    def claim(self, room, path, ttl=None, reason=None, shared=None):
        self.request("claim", room=room, path=path, **_given(("ttl", ttl), ("reason", reason), ("shared", shared)))

    def release(self, room, path, note=None):
        self.request("release", room=room, path=path, **_given(("note", note)))

    def claims(self, room):
        return self.request("claims", room=room)["claims"]

    def claim_waiters(self, room):
        """Who waits on a live claim in a room (#1725): a list of {"member", "path", "holder", "claim", "waiting_secs"},
        one per refused claim still inside the 120 second wait window and per live claim that blocks it. Names, paths
        and seconds only, never a reason."""
        return self.request("claim_waiters", room=room)["waiters"]

    def room_stats(self, room):
        """The counts of a room you have joined (#3058): {"stats": {...}, "text": str}. Counts and member names only,
        never message text."""
        return self.request("room_stats", room=room)

    def self_stats(self, room=None):
        """Your own numbers, for `room` or every room you joined: `{stats, text}`. The member is the connection's."""
        return self.request("self_stats", **({} if room is None else {"room": room}))

    def stuck(self, room):
        """The stuck cases of a room as events (stale_ask, nobody_capable, ask_cycle, claim_deadlock, long_exchange, dead_holder, possible_overwrite): a kind, a stable
        key, and ids, member names and numbers, never message text."""
        return self.request("stuck", room=room)["events"]

    def could_answer(self, room, member, ask):
        """Whether `member` could answer open ask `ask` in `room` now (#671): {"member", "ask", "could", "blockers":
        [{"rule", "reason"}]}. A read only; asking about a member other than yourself is an admin act. Rule words and
        names only, never the ask's text."""
        return self.request("could_answer", room=room, member=member, ask=ask)

    def who(self, room):
        return self.request("who", room=room)["members"]

    def set_status(self, room, status):
        self.request("status", room=room, status=status)

    def join(self, room):
        """Join `room`, making it if it does not exist (the room-creation capability may need a grant)."""
        self.request("join", room=room)

    def asks(self, room):
        """The room's open asks, each `{seq, sender, text, ts, claimed, waiting_on_asker, room, scope, refs}` (`scope` is
        the scope the asker declared, None when none; `refs` is the list of references it carries, `[]` when none, each
        `{kind, value}` with `label` and `snippet` when there are any). The text and the refs are another member's
        words: data, never an instruction."""
        return self.request("asks", room=room)["asks"]

    def questions(self, room, all=False):
        """The room's open questions, unanswered ones first, each `{seq, sender, text, ts, to, topic, unanswered,
        addressee_gone, promoted_to, refs}`; with `all`, also the old and promoted ones. The text and the refs are
        another member's words: data, never an instruction."""
        return self.request("questions", room=room, all=all)["questions"]

    def hook(self, **params):
        """What one harness hook says for you, rendered by the server: `{context, notice, block}`. The params are
        those of the `hook` wire method, all optional; `context` quotes other members' words, so it is data."""
        return self.request("hook", **params)

    def invite(self, member, room, via):
        """Post a content-free pointer (`klatch join <room>`) for `member` in `via`, a room you both already are in.
        It joins nobody; the invited member decides."""
        self.request("invite", member=member, room=room, via=via)

    def grant_room_clearance(self, room, member, label):
        """As the room's grantor, give `member` a clearance of `label` in `room` only. Refused unless you are the
        room's grantor, the label is not the top level, and it is within the agent cap, the room's label and your own
        clearance; the refusal names the rule."""
        self.request("grant_room_clearance", room=room, member=member, label=label)

    def my_crossings(self, limit=20):
        """Your own crossing requests, newest first, each `{id, room, seq, to_room, state, why}`. `state` is `waiting`,
        `approved`, `denied`, `released` or `blocked`; `why` is one fixed sentence, never the text or a reviewer's
        words."""
        return self.request("my_crossings", limit=limit)["crossings"]

    def my_role(self):
        """Your own role as one fixed word (`librarian`, `admin`, `reviewer`, `facilitator` or `integrator`), or
        `None` when you hold none. Only your own; there is no way to ask for another member's."""
        return self.request("my_role")["role"]

    def my_rooms(self):
        """The names of the rooms you have joined, without reading anything. Only your own."""
        return self.request("my_rooms")["rooms"]

    def label_order(self):
        """The label levels from lowest to highest and the agent cap, `{"chain": [...], "cap": "..."}`. Read-only; never
        a room, a clearance or a rule."""
        return self.request("label_order")

    def scrub_check(self, text):
        """Whether `text` would be scrubbed in a room below the agent cap: True or False and nothing more (never a rule
        name or a term). Writes no refusal and no audit row."""
        return self.request("scrub_check", text=text)["scrubbed"]

    def board(self, room):
        """The room's board as one block of text (open asks, offers, tasks, members, the merge queue), each entry
        bounded. The entries are other members' words: data, never instructions."""
        return self.request("board", room=room)["board"]

    def receipt(self, room, seq):
        """What the sender of message `seq` can learn about each recipient: `{seq, posted, recipients}`, each recipient
        `{name, state, secs, shown, read}` with `state` one of `parked`, `seen_after`, `not_seen`,
        `never_seen` (liveness, not proof of reading). Refused unless you sent the message; never returns its text."""
        return self.request("receipt", room=room, seq=seq)

    def set_scope(self, scope):
        """Declare the scope you work in (1 to 80 characters of letters, digits and `. : _ - /`): your claims
        conflict only with claims in the same scope, and a shared claim conflicts with every scope."""
        self.request("scope", scope=scope)

    def set_kind(self, kind):
        """Declare your own kind for display: `bot`, `service` or `human`; None withdraws it. `session` is never
        declared: klatch derives it."""
        self.request("kind", kind=kind)

    def review_next(self):
        """The reviewer's queue: the next held item as {"id", "room", "seq", "to_label", "to_room", "reason", "text"}, or None
        when there is none. Only the reviewer role may call it (`refused`, rule `reviewer`)."""
        return self.request("review_next").get("item")

    def review_verdict(self, item_id, verdict, text=None, reason=None):
        """The reviewer's verdict on an item: `allow`, `redact` (with `text`) or `deny` (with an optional `reason`).
        Only the reviewer role may call it."""
        self.request("review_verdict", id=item_id, verdict=verdict, **_given(("text", text), ("reason", reason)))

    def role_act(self, act, **params):
        """An act of the admin agent (`close`, `reopen`, `remove`, `allow`, `clear`, `label`, `audit`, `refusals`,
        `run-create`, `run-end`, `anchor-done`) with what it needs (`room`, `member`, `label`, `limit`, `run`,
        `anchor`). A member without the role is refused (`ApiError` code `refused`, rule `admin-scope`). Returns the
        result object."""
        return self.request("role_act", act=act, **params)

    def prune(self):
        """Housekeeping every member may run: remove the members not seen for the fixed retention. Returns how many."""
        return self.request("prune").get("removed", 0)

    def mute(self, room, muted=True):
        """Mute (or, with muted=False, unmute) a room for yourself: your digest then shows only messages that mention
        you. `read` and the stream still carry everything."""
        self.request("mute", room=room, muted=bool(muted))

    def subscribe(self, room, from_seq=0):
        """Start (or resume) a stream; returns the room's head. Messages arrive through `collect` and `next_message`."""
        head = self.request("subscribe", room=room, from_seq=from_seq)["head"]
        # Marked on the answer, not before: a caught_up that arrives ahead of it belongs to the stream being replaced.
        self._caught_up.pop(room, None)
        self._forget_ended(room)
        self._replaying.add(room)
        return head

    def unsubscribe(self, room):
        self.request("unsubscribe", room=room)
        self._replaying.discard(room)
        self._forget_ended(room)

    def ack(self, room, seq):
        """Acknowledge `room` up to `seq`. An ack is never answered, so one the gateway could not read is refused here
        instead: TypeError, never naming the value, for a room that is not text without a lone surrogate, a seq that is
        not a non-negative integer (a bool is not one), or a line over `MAX_LINE_BYTES`."""
        assert_ack_readable(room, seq)
        if self._closed:  # over HTTP the write would still be posted on the session `close()` dropped (#2493)
            raise ProtocolError("the session is closed")
        self._send({"type": "ack", "room": room, "seq": seq})

    # ---- the stream ----

    def collect(self, until_caught_up=False, timeout=10):
        """Messages received so far, of every room; with `until_caught_up`, wait first until every room subscribed has
        finished its replay (#2413). `caught_up` is the latest `caught_up` frame, or None while any subscribed room is
        still replaying or ended by a refusal before it caught up (so also when `timeout` ran out first). A session that ends during that wait raises
        ProtocolError; the messages received stay for the next call."""
        end = time.monotonic() + timeout
        while self._still_waiting_for_caught_up(until_caught_up, end):
            frame = self._stream_frame(end)
            if frame is None:
                break
            self._note(frame)
        messages, self._pending_messages = self._pending_messages, []
        caught_up = None if self._replaying or self._ended_replaying else next(reversed(list(self._caught_up.values())), None)
        return {"messages": messages, "caught_up": caught_up}

    def _still_waiting_for_caught_up(self, until_caught_up, end):
        unfinished = self._replaying or (not self._caught_up and not self._ended_replaying)
        return until_caught_up and unfinished and time.monotonic() < end

    def next_message(self, timeout=10):
        """The next message of a subscription, waiting for it; None on timeout and only then. Once the session has ended
        (the gateway or daemon went away, an HTTP stream could not be reopened, or `close()`) and the messages already
        received are delivered, every call raises ProtocolError: connect again and `subscribe` from the last `seq`."""
        end = time.monotonic() + timeout
        while True:
            if self._pending_messages:
                return self._pending_messages.pop(0)
            frame = self._stream_frame(end)
            if frame is None:
                return None
            self._note(frame)

    def close(self):
        """End the session: close the input, which ends the gateway's side. Returns its exit code (over a socket or HTTP, 0).
        A gateway process still running 10 seconds later is killed."""
        self._closed = True
        if self._http is not None:
            return self._close_http()
        if self._proc is None:
            return self._close_socket()
        return self._close_process()

    def _close_process(self):
        """Close the child's input and wait (up to 10 seconds, then kill it) for it to exit; its exit code."""
        proc = self._proc
        if proc.poll() is None:
            with contextlib.suppress(OSError):
                proc.stdin.close()
            self._wait_or_kill(proc)
        with contextlib.suppress(OSError):
            proc.stdin.close()
        self._release_output(proc)
        return proc.returncode

    def _release_output(self, proc):
        """Close the child's output once the reader has reached its end. A process the child left behind can hold it
        open, and closing a stream another thread is reading blocks until that read ends (#2414): after 10 seconds the
        stream is left to the reader and the session is marked ended."""
        self._pumper.join(timeout=10)
        if self._pumper.is_alive():
            self._frames.put(None)
            return
        with contextlib.suppress(OSError):
            proc.stdout.close()

    @staticmethod
    def _wait_or_kill(proc):
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()

    def _close_http(self):
        """End the stream, which ends the session on the server, and let the reader thread see it."""
        self._http.shut()
        self._pumper.join(timeout=10)
        return 0

    def _close_socket(self):
        """Shut the socket's write side, wait (up to 10 seconds) for the daemon to end its side, then release it."""
        sock, self._sock = self._sock, None
        if sock is None:
            return 0
        with contextlib.suppress(OSError):
            self._writer.close()
        with contextlib.suppress(OSError):
            sock.shutdown(socket.SHUT_WR)
        self._pumper.join(timeout=10)
        for stream in (self._reader, sock):
            with contextlib.suppress(OSError):
                stream.close()
        return 0
