"""The HTTP transport of `klatch_client`: `klatch-server http` as a reader and a writer of frame lines (#1114), with the
server-sent-events assembly and the reconnect that resubscribes. Private: `Client.connect_http` is the way in (the
wheel carries this module as `klatch/_klatch_http.py`)."""
import contextlib
import dataclasses
import http.client
import json
import socket
import threading
import time
import urllib.parse

if __package__:  # the wheel: klatch/_klatch_http.py beside klatch/_klatch_wire.py
    from ._klatch_wire import ApiError, ProtocolError, encode_line
else:  # the source tree: clients/python on the path
    from _klatch_wire import ApiError, ProtocolError, encode_line


@dataclasses.dataclass(frozen=True)
class _HttpTarget:
    """Where an HTTP session goes and who it is."""

    host: str
    port: int
    member: str
    token: str


@dataclasses.dataclass(frozen=True)
class _HttpPatience:
    """How long an HTTP session waits to connect and how hard it tries to reopen a stream."""

    connect_timeout: float
    reconnect_attempts: int
    reconnect_delay: float


class _HttpTransport:
    """`klatch-server http` as a reader and a writer for `Client._start` (#1114). The reader opens `GET /v1/stream`
    with the credential, reads the `X-Klatch-Session` header, and yields the `data:` of each server-sent event, which is
    one frame line exactly. The writer POSTs each line to `/v1/frames` with that header; the answer comes on the
    stream, as it does on the daemon's connection. When the stream ends without a `close()` (the server went away, a
    reset), the reader opens a new one, drops the `hello` of the new session and resubscribes every room that was
    subscribed from the last `seq` seen in it, so the caller sees no gap and no repeat. `shut()` ends whatever the
    reader is waiting on during that (the stream request, the wait before the next attempt, a resubscribe's answer);
    only a connect in progress runs to its end, bounded by `connect_timeout` (#2476)."""

    def __init__(self, target, patience):
        self.host, self.port, self.member, self.token = target.host, target.port, target.member, target.token
        self.connect_timeout = patience.connect_timeout
        self.reconnect_attempts, self.reconnect_delay = patience.reconnect_attempts, patience.reconnect_delay
        self.closed = False
        self._closing = threading.Event()  # set by `shut()`: ends the wait before the next reconnect attempt
        self._awaiting = None  # the socket of a request the reader awaits the answer of; `shut()` shuts it
        self.session = None
        self._conn = None
        self._stream = None
        self._lock = threading.Lock()
        self.hello_wanted = True
        self._fail = None  # an error to raise on the next read (a test hook: the platform's reset is not portable)
        self._subs = {}  # room -> the from_seq to resume from
        self._asked = {}  # request id -> (room, from_seq) of a subscribe not answered yet
        self._leaving = {}  # request id -> (room, ids of its subscribes still asked) of an unsubscribe not answered yet
        self._rid = 0
        self._resubs = {}  # request id -> room of a resubscribe not answered yet
        self._notices = []  # frame lines for the reader to hand on: a room that could not be resubscribed (#2485)
        self.reader = _HttpReader(self)
        self.writer = _HttpWriter(self)

    def _headers(self):
        return {"Authorization": f"Bearer {self.token}", "X-Klatch-Member": self.member}

    @staticmethod
    def _session_of(resp):
        """The session a stream response opens, or the error its status or headers call for."""
        if resp.status == 401:
            raise ApiError("identity.refused", "the server refused the credential")
        if resp.status != 200:
            raise OSError(f"the server answered {resp.status} to the stream")
        session = resp.getheader("X-Klatch-Session")
        if not session:
            raise ProtocolError("the stream has no X-Klatch-Session header")
        return session

    def open_stream(self):
        """Open a session. Raises ApiError (`identity.refused`) for a 401, OSError when nothing listens."""
        conn = http.client.HTTPConnection(self.host, self.port, timeout=self.connect_timeout)
        try:
            conn.request("GET", "/v1/stream", headers={**self._headers(), "Accept": "text/event-stream"})
            sock = conn.sock  # the response closes the connection's reference to it; close() needs the socket itself
            self._await(sock)
            resp = conn.getresponse()
            session = self._session_of(resp)
            sock.settimeout(None)  # heartbeats keep a healthy stream busy; close() unblocks the read
        except BaseException:
            conn.close()
            raise
        finally:
            self._answered()
        with self._lock:
            if not self.closed:  # `shut()` sets it before it takes the lock, so one of the two closes the stream
                self._conn, self._stream, self.session = (conn, sock), resp, session
                return
        self._drop(conn, sock)
        raise OSError("the session is closed")

    def _await(self, sock):
        """The reader is about to wait for an answer on `sock`: let `shut()` reach it. OSError once the session is closed."""
        with self._lock:
            if self.closed:
                raise OSError("the session is closed")
            self._awaiting = sock

    def _answered(self):
        with self._lock:
            self._awaiting = None

    @staticmethod
    def _drop(conn, sock):
        with contextlib.suppress(OSError):
            sock.shutdown(socket.SHUT_RDWR)
        conn.close()

    def fail_next_read(self, error):
        self._fail = error

    def readline(self):
        error, self._fail = self._fail, None
        if error is not None:
            raise error
        stream = self._stream
        return stream.readline() if stream is not None else b""

    def _post_once(self, body, by_reader=False):
        """One POST of `body` to `/v1/frames`; the status the server answered."""
        conn = http.client.HTTPConnection(self.host, self.port, timeout=self.connect_timeout)
        try:
            conn.request(
                "POST",
                "/v1/frames",
                body=body,
                headers={**self._headers(), "X-Klatch-Session": self.session or "", "Content-Type": "application/x-ndjson"},
            )
            if by_reader:  # nobody else can end the reader's wait; a caller's post is the caller's own to wait for
                self._await(conn.sock)
            resp = conn.getresponse()
            resp.read()
            return resp.status
        finally:
            if by_reader:
                self._answered()
            conn.close()

    def _inbox_full_and_worth_a_retry(self, status, attempt):
        return status == 429 and attempt < 39 and not self.closed

    def post(self, text, by_reader=False):
        body = text.encode("utf-8")
        for attempt in range(40):
            status = self._post_once(body, by_reader)
            if status == 202:
                return
            if not self._inbox_full_and_worth_a_retry(status, attempt):
                raise OSError(f"the server answered {status} to a post")
            time.sleep(0.05)  # the session's inbox is full: it drains, so try again

    @staticmethod
    def _request_frame(line):
        """The request frame a sent line holds, or None when it is not one."""
        try:
            frame = json.loads(line)
        except ValueError:
            return None
        if isinstance(frame, dict) and frame.get("type") == "request":
            return frame
        return None

    def note_sent(self, line):
        """Note a request about to be posted. A subscribe is only asked for until the gateway answers it ok; an
        unsubscribe forgets the room only once the gateway answers it ok (#2484), and then also any subscribe of the
        room that was still waiting for its answer when the unsubscribe was sent."""
        frame = self._request_frame(line)
        if frame is None:
            return
        params = frame.get("params") or {}
        room = params.get("room")
        method = frame.get("method")
        if method == "subscribe" and isinstance(room, str):
            with self._lock:
                self._asked[frame.get("id")] = (room, params.get("from_seq", 0))
        elif method == "unsubscribe":
            with self._lock:
                before = [rid for rid, (asked, _) in self._asked.items() if asked == room]
                self._leaving[frame.get("id")] = (room, before)

    def note_failed(self, line):
        """The post of a line failed: a subscribe it held was not made, an unsubscribe it held left the room as it was."""
        frame = self._request_frame(line)
        if frame is not None:
            with self._lock:
                self._asked.pop(frame.get("id"), None)
                self._leaving.pop(frame.get("id"), None)

    def _note_answer(self, frame):
        """The answer to a subscribe: an ok one is a room to resubscribe, an error leaves what was there (#2473). A `from_seq` beyond the
        head the gateway answers with is the head, as the gateway reads it (#2648): resuming from the number asked would skip
        what is posted while the stream is down."""
        with self._lock:
            asked = self._asked.pop(frame.get("id"), None)
            ok = frame.get("ok") is True
            refused = self._resubs.pop(frame.get("id"), None)
            if refused is not None and not ok:
                self._notices.append(self._unsubscribed_notice(refused))
            if asked is not None and ok:
                head = (frame.get("result") or {}).get("head")
                from_seq = asked[1]
                if isinstance(head, int) and not isinstance(head, bool) and isinstance(from_seq, int):
                    from_seq = min(from_seq, head)
                self._subs[asked[0]] = from_seq
            leaving = self._leaving.pop(frame.get("id"), None)
            if leaving is not None and ok:
                room, before = leaving
                self._subs.pop(room, None)
                for rid in before:
                    self._asked.pop(rid, None)

    def note_seen(self, frame):
        if frame.get("type") == "response":
            return self._note_answer(frame)
        if frame.get("type") != "message":
            return
        room, seq = frame.get("room"), frame.get("seq")
        if room in self._subs and isinstance(seq, int):
            self._subs[room] = seq

    def reconnect(self):
        """A new session in place of one that ended; True when it is open and its rooms are resubscribed."""
        self._release()
        for attempt in range(self.reconnect_attempts):
            if self.closed:
                return False
            try:
                self.open_stream()
                return True
            except (OSError, ProtocolError, ApiError, http.client.HTTPException):
                pass
            # outside the `except`: the error would keep the refused response, and so its connection, for the wait
            self._closing.wait(self.reconnect_delay * (attempt + 1))
        return False

    @staticmethod
    def _unsubscribed_notice(room):
        """The refusal frame that names a room that could not be resubscribed: `ended_rooms()` lists it (#2485)."""
        reason = "the room could not be resubscribed after a reconnect"
        return encode_line({"v": 1, "type": "refusal", "room": room, "rule": "stream.backend", "reason": reason}).rstrip("\n")

    def resubscribe(self):
        """Subscribe every remembered room on the new session. A room whose post fails, or whose subscribe the gateway
        answers with an error, is reported to the reader's caller as a refusal naming it and stays remembered, so the
        next reconnect tries it again; the rooms after it are still tried (#2485)."""
        self._resubs.clear()  # an answer lost with the old stream is never coming
        for room, seq in list(self._subs.items()):
            self._rid += 1
            rid = f"r{self._rid}"
            line = encode_line({"type": "request", "id": rid, "method": "subscribe", "params": {"room": room, "from_seq": seq}})
            self._resubs[rid] = room
            try:
                self.post(line, by_reader=True)
            except (OSError, http.client.HTTPException):
                self._resubs.pop(rid, None)
                if not self.closed:
                    self._notices.append(self._unsubscribed_notice(room))

    def take_notices(self):
        notices, self._notices = self._notices, []
        return notices

    def _release(self):
        with self._lock:
            conn, self._conn, self._stream = self._conn, None, None
        if conn is not None:
            self._drop(*conn)

    def shut(self):
        self.closed = True
        self._closing.set()
        with self._lock:
            if self._awaiting is not None:
                with contextlib.suppress(OSError):
                    self._awaiting.shutdown(socket.SHUT_RDWR)  # the reader's read of the answer ends at once
        self._release()


class _HttpWriter:
    def __init__(self, transport):
        self._t = transport

    def write(self, text):
        self._t.note_sent(text)  # before the post: the answer can be read before the post returns
        try:
            self._t.post(text)  # an OSError here is the caller's ProtocolError (`Client._send`)
        except BaseException:
            self._t.note_failed(text)
            raise

    def flush(self):
        pass

    def close(self):
        pass


class _EventAssembler:
    """Builds the frame lines of a server-sent-events stream from its lines: the `data:` lines of an event, ended by a
    blank line, are one frame line. The first frame of a session is its hello."""

    def __init__(self):
        self.reset()

    def reset(self):
        self.data = []
        self.first = True

    def feed(self, line):
        """Take one line of the stream. When it ends an event, the pair (frame line, is it the hello of a session);
        otherwise None."""
        if line == "":
            return self._finish() if self.data else None
        if line.startswith("data:"):
            self.data.append(line[6:] if line[5:6] == " " else line[5:])
        return None

    def _finish(self):
        frame_line, self.data = "\n".join(self.data), []
        hello = self.first and _HttpReader._is_hello(frame_line)
        self.first = False
        return frame_line, hello


class _HttpReader:
    """Iterates the frame lines of the stream across reconnects."""

    def __init__(self, transport):
        self._t = transport

    def __iter__(self):
        t = self._t
        events = _EventAssembler()
        while not t.closed:
            raw = self._readline()
            if raw:
                frame_line = self._accept(events.feed(raw.decode("utf-8", "replace").rstrip("\r\n")))
                if frame_line is not None:
                    yield frame_line
            elif self._resume():
                events.reset()
            else:
                return
            yield from t.take_notices()

    def _readline(self):
        try:
            return self._t.readline()
        except (OSError, ValueError, http.client.HTTPException):
            return b""

    def _accept(self, event):
        """The frame line of a finished event worth passing on, or None (no event yet, or the hello of a reconnect, which
        the caller already has)."""
        if event is None:
            return None
        frame_line, hello = event
        if hello and not self._t.hello_wanted:
            return None
        self._note(frame_line)
        return frame_line

    def _resume(self):
        """The stream ended: open a new session and resubscribe. False when the client is closed or none could be opened."""
        t = self._t
        if t.closed or not t.reconnect():
            return False
        t.hello_wanted = False
        t.resubscribe()
        return True

    @staticmethod
    def _is_hello(line):
        try:
            return json.loads(line).get("type") == "hello"
        except (ValueError, AttributeError):
            return False

    def _note(self, frame_line):
        try:
            frame = json.loads(frame_line)
        except ValueError:
            return
        if isinstance(frame, dict):
            self._t.note_seen(frame)

    def close(self):
        pass


_LOOPBACK_HOSTS = ("127.0.0.1", "::1", "localhost")


def _loopback_endpoint(url):
    """The (host, port) of a plain `http` url to a loopback address, or ValueError."""
    parts = urllib.parse.urlsplit(url)
    plain_loopback = (parts.scheme == "http", parts.hostname in _LOOPBACK_HOSTS, parts.port is not None)
    if not all(plain_loopback):
        raise ValueError("the url is http://127.0.0.1:PORT (plain http, loopback only)")
    return parts.hostname, parts.port
