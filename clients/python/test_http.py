"""The HTTP and server-sent-events transport of the Python client (#1114) for `klatch-server http` (#1059).

The success path runs against a small in-process server that speaks the same wire (`GET /v1/stream` as server-sent
events with `X-Klatch-Session`, `POST /v1/frames` with that header), because it can drop a stream
on demand. The whole conformance scenario over the real `klatch-server http`, with a credential issued per member in a
throwaway store, is `ConformanceOverHttp` in test_conformance.py (#1123). The refusal path runs against the real server here.
Every wait has a deadline, no test reads a stream to its end, and every error is injected, not provoked from the
platform (a peer that dies is ECONNRESET on Linux and a clean end on macOS).
"""
import contextlib
import json
import os
import queue
import re
import shutil
import signal
import subprocess
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import klatch_client as kc
from daemon_wait import await_line, open_log

HERE = os.path.dirname(os.path.abspath(__file__))
SERVER_BIN = os.environ.get("KLATCH_SERVER_BIN") or os.path.join(HERE, "..", "..", "proto", "target", "debug", "klatch-server")
TOKEN = "tok-secret-1"
WAIT = 5
HOLD = 600  # a deadline or wait far longer than any test: only close() can end what is bounded by it (#2476)


def event(frame):
    kind = frame["type"]
    head = f"event: {kind}\n"
    if kind == "message":
        head += f"id: {frame['room']}:{frame['seq']}\n"
    return (head + "data: " + json.dumps(frame, separators=(",", ":")) + "\n\n").encode()


HELLO_FRAME = {"v": 1, "type": "hello", "attribution": "verified", "clearance": "public"}


class _Handler(BaseHTTPRequestHandler):
    """One request of the fake `klatch-server http`; the state is the FakeServer in `self.server.fake`."""

    protocol_version = "HTTP/1.0"

    def log_message(self, *a):
        pass

    @property
    def fake(self):
        return self.server.fake

    def authorized(self):
        return (
            self.headers.get("Authorization") == f"Bearer {self.fake.token}"
            and self.headers.get("X-Klatch-Member") == self.fake.member
        )

    def reply(self, status, body=b""):
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.fake.requests.append(("GET", self.path, dict(self.headers), b""))
        if self.path != "/v1/stream" or not self.authorized():
            return self.reply(401, b"unauthorized")
        if self.fake.on_get == "hold":
            return self.hold()
        if self.fake.on_get == "refuse":
            self.reply(503, b"not now")
            return self.hold()
        if self.fake.garbled_gets > 0:
            self.fake.garbled_gets -= 1
            return self.wfile.write(b"not http\r\n\r\n")
        if self.fake.gate is not None:
            self.fake.held.set()
            self.fake.gate.wait(WAIT)
        sid, out = self.fake.open_session()
        with contextlib.suppress(ConnectionError):  # a client that closed while it was held at the gate is gone
            self.stream(sid, out)

    def stream(self, sid, out):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("X-Klatch-Session", sid)
        self.end_headers()
        self.wfile.write(event({**HELLO_FRAME, "member": self.fake.member}))
        self.wfile.write(b": a comment line the client ignores\n\n")
        self.wfile.flush()
        self.pump(sid, out)

    def hold(self):
        """Say that a request is held, then wait until the client drops its connection and say that too."""
        self.fake.held.set()
        self.connection.settimeout(HOLD)
        with contextlib.suppress(OSError):
            while self.connection.recv(4096):
                pass
        self.fake.dropped.set()

    def pump(self, sid, out):
        """Write what the session is sent until it is told to end or the peer goes."""
        try:
            while True:
                item = out.get(timeout=30)
                if item is None:
                    return
                self.wfile.write(item)
                self.wfile.flush()
        except (OSError, queue.Empty):
            pass
        finally:
            with self.fake.lock:
                self.fake.sessions.pop(sid, None)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", "0")))
        self.fake.requests.append(("POST", self.path, dict(self.headers), body))
        if self.path != "/v1/frames" or not self.authorized():
            return self.reply(401, b"unauthorized")
        session = self.fake.sessions.get(self.headers.get("X-Klatch-Session"))
        if session is None:
            return self.reply(404, b"no such session")
        if self.fake.hold_posts:
            return self.hold()
        if self.fake.posts_refused > 0:
            self.fake.posts_refused -= 1
            return self.reply(429, b"the session is busy; retry")
        frames = [json.loads(line) for line in body.decode().splitlines()]
        if any(self.fake.fails(f) for f in frames):
            return self.reply(500, b"failed")
        for frame in frames:
            self.fake.handle(session, frame)
        self.reply(202)


class FakeServer:
    """The wire of `klatch-server http`, with one member: records what it was sent, keeps rooms in memory."""

    def __init__(self, member="w-1", token=TOKEN):
        self.member, self.token = member, token
        self.lock = threading.Lock()
        self.rooms = {}  # room -> list of message frames
        self.sessions = {}  # id -> {"out": Queue, "subs": set}
        self.requests = []  # (method, path, headers dict, body)
        self.posts_refused = 0  # answer this many posts with 429 before accepting
        self.fails = lambda frame: False  # a post holding a frame this is true for is answered 500 and not handled
        self.refuses = lambda frame: False  # a request this is true for is answered with an error and not run
        self.opened = 0
        self.gate = None  # an Event: a stream is not answered until it is set
        self.held = threading.Event()  # a request is waiting at the gate, or is held
        self.on_get = None  # "hold": a stream request is not answered; "refuse": it is answered 503
        self.garbled_gets = 0  # answer this many stream requests with a line that is not HTTP
        self.hold_posts = False  # a post is not answered
        self.dropped = threading.Event()  # the client dropped the connection of a held or refused request
        self.httpd = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
        self.httpd.fake = self
        self.httpd.daemon_threads = True
        self.port = self.httpd.server_address[1]
        threading.Thread(target=self.httpd.serve_forever, daemon=True).start()

    def open_session(self):
        with self.lock:
            self.opened += 1
            sid = f"s{self.opened}"
            out = queue.Queue()
            self.sessions[sid] = {"out": out, "subs": set()}
        return sid, out

    @property
    def url(self):
        return f"http://127.0.0.1:{self.port}"

    def handle(self, session, frame):
        if frame["type"] != "request":
            return
        method, params, rid = frame["method"], frame["params"], frame["id"]
        if self.refuses(frame):
            error = {"code": "refused", "message": "no"}
            session["out"].put(event({"v": 1, "type": "response", "id": rid, "ok": False, "error": error}))
            return
        with self.lock:
            result, replay = self._act(method, params, session)
        session["out"].put(event({"v": 1, "type": "response", "id": rid, "ok": True, "result": result}))
        if method == "subscribe":
            for m in replay:
                session["out"].put(event(m))
            session["out"].put(event({"v": 1, "type": "caught_up", "room": params["room"], "head": result["head"]}))

    def _act(self, method, params, session):
        """What a request does to the rooms, under the lock: (its result, the messages to replay)."""
        acts = {"post": self._act_post, "subscribe": self._act_subscribe, "unsubscribe": self._act_unsubscribe}
        return acts.get(method, lambda params, session: ({}, []))(params, session)

    def _act_post(self, params, session):
        msgs = self.rooms.setdefault(params["room"], [])
        msgs.append(self.message(params["room"], len(msgs) + 1, params["body"]))
        for other in self.sessions.values():
            if params["room"] in other["subs"]:
                other["out"].put(event(msgs[-1]))
        return {"seq": len(msgs), "id": f"m{len(msgs)}"}, []

    def _act_subscribe(self, params, session):
        room = params["room"]
        session["subs"].add(room)
        msgs = self.rooms.setdefault(room, [])
        return {"head": len(msgs)}, [m for m in msgs if m["seq"] > params["from_seq"]]

    def _act_unsubscribe(self, params, session):
        session["subs"].discard(params["room"])
        return {}, []

    @staticmethod
    def message(room, seq, body):
        return {"v": 1, "type": "message", "room": room, "seq": seq, "id": f"m{seq}", "sender": "other", "attribution": "verified", "label": "public", "body": body, "ts": seq}

    def say(self, room, body):
        """A message from someone else, delivered to the subscribed sessions."""
        with self.lock:
            msgs = self.rooms.setdefault(room, [])
            msgs.append(self.message(room, len(msgs) + 1, body))
            for s in self.sessions.values():
                if room in s["subs"]:
                    s["out"].put(event(msgs[-1]))

    def drop_streams(self):
        """End every open stream the way a peer that goes away does (a clean end of the body)."""
        with self.lock:
            for s in self.sessions.values():
                s["out"].put(None)

    def posted_frames(self):
        """Every frame the clients POSTed, in order."""
        for method, _path, _headers, body in self.requests:
            if method == "POST":
                yield from (json.loads(line) for line in body.decode().splitlines())

    def subscribes(self):
        return [f["params"] for f in self.posted_frames() if f.get("method") == "subscribe"]

    def close(self):
        self.drop_streams()
        self.httpd.shutdown()
        self.httpd.server_close()


class HttpClient(unittest.TestCase):
    def setUp(self):
        self.server = FakeServer()
        self.addCleanup(self.server.close)
        self.clients = []
        self.addCleanup(lambda: [c.close() for c in self.clients])

    def connect(self, **kw):
        c = kc.Client.connect_http(self.server.url, member="w-1", token=TOKEN, **kw)
        self.clients.append(c)
        return c

    def test_the_hello_is_read_first_and_who_you_are_comes_from_the_credential(self):
        c = self.connect()
        self.assertEqual((c.member, c.attribution, c.clearance), ("w-1", "verified", "public"))
        get = self.server.requests[0]
        self.assertEqual((get[0], get[1]), ("GET", "/v1/stream"))
        self.assertEqual(get[2]["Authorization"], f"Bearer {TOKEN}")
        self.assertEqual(get[2]["X-Klatch-Member"], "w-1")

    def test_a_request_is_a_post_with_the_session_header_and_its_response_comes_on_the_stream(self):
        c = self.connect()
        self.assertEqual(c.post("lobby", "hello")["seq"], 1)
        post = [r for r in self.server.requests if r[0] == "POST"][0]
        self.assertEqual(post[1], "/v1/frames")
        self.assertEqual(post[2]["X-Klatch-Session"], "s1")
        self.assertEqual(post[2]["Authorization"], f"Bearer {TOKEN}")
        frame = json.loads(post[3])
        self.assertEqual((frame["v"], frame["type"], frame["method"]), (1, "request", "post"))

    def test_history_then_live_messages_arrive_with_the_servers_sequence_numbers(self):
        self.server.say("lobby", "one")
        self.server.say("lobby", "two")
        c = self.connect()
        c.subscribe("lobby", from_seq=0)
        got = c.collect(until_caught_up=True, timeout=WAIT)
        self.assertEqual([m["seq"] for m in got["messages"]], [1, 2])
        self.assertIsNotNone(got["caught_up"])
        self.server.say("lobby", "three")
        self.assertEqual(c.next_message(timeout=WAIT)["seq"], 3)

    def test_a_comment_line_and_unknown_fields_are_ignored(self):
        c = self.connect()
        self.assertEqual(c.post("lobby", "x")["seq"], 1)  # the comment line after hello did not break the stream

    def test_a_dropped_stream_reconnects_and_resubscribes_from_the_last_seq_without_a_repeat(self):
        c = self.connect()
        c.subscribe("lobby", from_seq=0)
        c.post("lobby", "one")
        c.post("lobby", "two")
        self.assertEqual([c.next_message(timeout=WAIT)["seq"] for _ in range(2)], [1, 2])
        self.server.drop_streams()
        deadline = time.monotonic() + WAIT
        while len(self.server.subscribes()) < 2 and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertEqual(self.server.subscribes()[1], {"room": "lobby", "from_seq": 2})
        self.assertEqual(self.server.opened, 2)
        self.server.say("lobby", "three")
        self.assertEqual(c.next_message(timeout=WAIT)["seq"], 3)
        self.assertIsNone(c.next_message(timeout=0.3))  # nothing replayed twice
        self.assertEqual(c.post("lobby", "four")["seq"], 4)  # requests use the new session

    def test_a_reconnect_answered_with_something_that_is_not_http_is_a_failed_attempt(self):
        c = self.connect(reconnect_delay=0.01)
        c.subscribe("lobby", 0)
        self.server.garbled_gets = 1
        self.server.drop_streams()
        self.server.say("lobby", "after")
        self.assertEqual(c.next_message(WAIT)["body"], "after")

    def test_an_unsubscribed_room_is_not_resubscribed(self):
        c = self.connect()
        c.subscribe("lobby", from_seq=0)
        c.unsubscribe("lobby")
        self.server.drop_streams()
        deadline = time.monotonic() + WAIT
        while self.server.opened < 2 and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertEqual(self.server.opened, 2)
        self.assertEqual(len(self.server.subscribes()), 1)

    def resubscribed(self, c, room):
        """Drop the stream; what was subscribed on the new session once `room` is live again on it."""
        before = len(self.server.subscribes())
        self.server.drop_streams()
        deadline = time.monotonic() + WAIT
        while not any(room in s["subs"] and sid != "s1" for sid, s in list(self.server.sessions.items())):
            self.assertLess(time.monotonic(), deadline, "no resubscribe")
            time.sleep(0.01)
        self.server.say(room, "after")
        self.assertEqual(c.next_message(timeout=WAIT)["body"], "after")  # the reader resubscribes all before it reads
        return self.server.subscribes()[before:]

    def test_a_subscribe_whose_post_failed_is_not_resubscribed(self):
        c = self.connect()
        self.server.fails = lambda f: f.get("params", {}).get("room") == "bad"
        with self.assertRaisesRegex(kc.ProtocolError, "answered 500"):
            c.subscribe("bad", 0)
        self.server.fails = lambda f: False
        c.subscribe("lobby", 0)
        self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 0}])

    def live_on(self, session, rooms):
        """Wait until `session` is subscribed to all of `rooms`."""
        deadline = time.monotonic() + WAIT
        while not (session in self.server.sessions and set(rooms) <= self.server.sessions[session]["subs"]):
            self.assertLess(time.monotonic(), deadline, f"{session} never subscribed to {rooms}")
            time.sleep(0.01)

    def test_a_resubscribe_that_fails_is_reported_and_the_rooms_after_it_are_still_resubscribed_and_it_is_retried(self):
        for how in ("fails", "refuses"):
            with self.subTest(how):
                self.setUp()
                c = self.connect()
                for room in ("a", "b", "c"):
                    c.subscribe(room, 0)
                setattr(self.server, how, lambda f: f["method"] == "subscribe" and f["params"]["room"] == "b")
                self.server.drop_streams()
                self.live_on("s2", ["a", "c"])  # the room after the failed one is subscribed
                self.assertNotIn("b", self.server.sessions["s2"]["subs"])
                self.server.say("a", "after")
                self.assertEqual(c.next_message(timeout=WAIT)["body"], "after")
                self.assertEqual(c.ended_rooms(), ["b"])  # the caller can tell it from a quiet room
                self.assertEqual([r["rule"] for r in c.refusals], ["stream.backend"])
                setattr(self.server, how, lambda f: False)
                self.server.drop_streams()
                self.live_on("s3", ["a", "b", "c"])  # the next reconnect retries it

    def test_a_subscribe_beyond_the_room_head_resubscribes_from_the_head(self):
        c = self.connect()
        c.subscribe("lobby", 1000)
        self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 0}])

    def test_a_subscribe_inside_the_room_head_keeps_its_from_seq(self):
        c = self.connect()
        self.server.say("lobby", "one")
        self.server.say("lobby", "two")
        c.subscribe("lobby", 1)
        self.assertEqual(c.next_message(timeout=WAIT)["body"], "two")
        self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 2}])

    def test_a_subscribe_answered_with_an_error_is_not_resubscribed(self):
        c = self.connect()
        self.server.refuses = lambda f: f["params"].get("room") == "bad"
        with self.assertRaises(kc.ApiError):
            c.subscribe("bad", 0)
        self.server.refuses = lambda f: False
        c.subscribe("lobby", 0)
        self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 0}])

    def test_a_failed_second_subscribe_keeps_the_resume_point_of_the_first(self):
        for how in ("fails", "refuses"):
            with self.subTest(how):
                self.setUp()
                self.server.say("lobby", "one")
                c = self.connect()
                c.subscribe("lobby", 0)
                self.assertEqual(c.next_message(timeout=WAIT)["seq"], 1)
                setattr(self.server, how, lambda f: f["method"] == "subscribe")
                with self.assertRaises((kc.ProtocolError, kc.ApiError)):
                    c.subscribe("lobby", 0)
                setattr(self.server, how, lambda f: False)
                self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 1}])

    def test_a_room_whose_unsubscribe_post_failed_is_still_resubscribed(self):
        c = self.connect()
        c.subscribe("lobby", 0)
        self.server.fails = lambda f: f["method"] == "unsubscribe"
        with self.assertRaisesRegex(kc.ProtocolError, "answered 500"):
            c.unsubscribe("lobby")
        self.server.fails = lambda f: False
        self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 0}])

    def test_a_room_whose_unsubscribe_was_answered_with_an_error_is_still_resubscribed(self):
        c = self.connect()
        c.subscribe("lobby", 0)
        self.server.refuses = lambda f: f["method"] == "unsubscribe"
        with self.assertRaises(kc.ApiError):
            c.unsubscribe("lobby")
        self.server.refuses = lambda f: False
        self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 0}])

    def test_a_subscribe_after_an_unsubscribe_survives_the_unsubscribe_answer(self):
        c = self.connect()
        c.subscribe("lobby", 0)
        c.unsubscribe("lobby")
        c.subscribe("lobby", 0)
        self.assertEqual(self.resubscribed(c, "lobby"), [{"room": "lobby", "from_seq": 0}])

    def test_an_error_injected_into_the_reader_is_a_dropped_stream_not_a_crash(self):
        raised = []
        old = threading.excepthook
        threading.excepthook = lambda args: raised.append(args)
        self.addCleanup(setattr, threading, "excepthook", old)
        c = self.connect()
        c.subscribe("lobby", from_seq=0)
        c.post("lobby", "one")
        self.assertEqual(c.next_message(timeout=WAIT)["seq"], 1)

        # the reader is blocked in the real stream; the next line it gets is followed by an injected reset
        c._http.fail_next_read(ConnectionResetError(104, "Connection reset by peer"))
        self.server.say("lobby", "two")  # half of this event is read, then the reset: it is replayed from seq 1
        self.assertEqual(c.next_message(timeout=WAIT)["seq"], 2)
        self.assertEqual(self.server.opened, 2)
        self.assertEqual(self.server.subscribes()[1], {"room": "lobby", "from_seq": 1})
        self.assertIsNone(c.next_message(timeout=0.3))
        self.assertEqual(raised, [])

    def test_a_server_that_stays_gone_ends_the_session_with_a_protocol_error(self):
        c = self.connect(reconnect_attempts=2, reconnect_delay=0.01)
        self.server.close()
        with self.assertRaises(kc.ProtocolError):
            c.request("post", room="lobby", body="x")

    def test_a_stream_that_cannot_be_reopened_is_not_a_quiet_room(self):
        c = self.connect(reconnect_attempts=2, reconnect_delay=0.01)
        c.subscribe("lobby", from_seq=0)
        self.server.close()
        for _ in range(2):
            with self.assertRaisesRegex(kc.ProtocolError, "the gateway closed the session"):
                c.next_message(timeout=WAIT)

    def test_a_busy_session_is_retried_and_an_ended_one_is_a_protocol_error(self):
        c = self.connect()
        self.server.posts_refused = 2
        self.assertEqual(c.post("lobby", "x")["seq"], 1)
        with self.server.lock:
            self.server.sessions.clear()  # the session has ended on the server
        with self.assertRaises(kc.ProtocolError):
            c._send({"type": "ack", "room": "lobby", "seq": 1})

    def test_a_refused_credential_is_identity_refused_and_never_repeats_the_token(self):
        with self.assertRaises(kc.ApiError) as ctx:
            kc.Client.connect_http(self.server.url, member="w-1", token="wrong-token-value")
        self.assertEqual(ctx.exception.code, "identity.refused")
        self.assertNotIn("wrong-token-value", str(ctx.exception))
        with self.assertRaises(kc.ApiError) as ctx:
            kc.Client.connect_http(self.server.url, member="someone-else", token=TOKEN)
        self.assertEqual(ctx.exception.code, "identity.refused")
        self.assertNotIn(TOKEN, str(ctx.exception))

    def test_a_member_without_a_token_or_the_reverse_is_refused_before_anything_is_sent(self):
        for kw in ({"member": "w-1"}, {"token": "t"}, {}):
            with self.assertRaises(ValueError):
                kc.Client.connect_http(self.server.url, **kw)
        self.assertEqual(self.server.requests, [])

    def test_only_a_loopback_http_url_is_accepted(self):
        for url in ("https://127.0.0.1:1", "http://example.com:80", "ftp://127.0.0.1:1", "127.0.0.1:1"):
            with self.assertRaises(ValueError, msg=url):
                kc.Client.connect_http(url, member="w-1", token=TOKEN)
        self.assertEqual(self.server.requests, [])

    def test_a_refused_credential_is_an_api_error_and_nothing_else(self):
        try:
            kc.Client.connect_http(self.server.url, member="w-1", token="wrong")
            got = None
        except Exception as e:  # noqa: BLE001 (the type itself is what is checked)
            got = e
        self.assertIsInstance(got, kc.ApiError)
        self.assertEqual((got.code, got.message), ("identity.refused", "the server refused the credential"))

    def test_a_busy_session_is_posted_again_until_it_takes_the_frame(self):
        c = self.connect()
        self.server.posts_refused = 3
        try:
            got = c.post("lobby", "x")
        except Exception as e:  # noqa: BLE001
            got = e
        self.assertEqual(got, {"seq": 1, "id": "m1"})
        posts = [r for r in self.server.requests if r[0] == "POST" and json.loads(r[3]).get("method") == "post"]
        self.assertEqual(len(posts), 4)

    def test_a_post_the_server_does_not_take_is_a_protocol_error_naming_the_status(self):
        c = self.connect()
        with self.server.lock:
            self.server.sessions.clear()
        try:
            c.ack("lobby", 1)
            got = None
        except Exception as e:  # noqa: BLE001
            got = e
        self.assertIsInstance(got, kc.ProtocolError)
        self.assertEqual(str(got), "the session is closed: the server answered 404 to a post")

    def test_a_url_that_is_not_loopback_http_is_a_value_error_with_its_rule(self):
        port = self.server.port
        for url in (f"https://127.0.0.1:{port}", f"ftp://127.0.0.1:{port}", "http://127.0.0.1"):
            try:
                kc.Client.connect_http(url, member="w-1", token=TOKEN, connect_timeout=2)
                got = None
            except Exception as e:  # noqa: BLE001
                got = e
            self.assertEqual((type(got), str(got)), (ValueError, "the url is http://127.0.0.1:PORT (plain http, loopback only)"), url)
        self.assertEqual(self.server.requests, [])

    def test_the_one_space_after_data_is_not_part_of_the_frame_line(self):
        import _klatch_http  # the assembler is private; this pins the server-sent-events rule it follows

        events = _klatch_http._EventAssembler()
        self.assertIsNone(events.feed("data: {\"a\":"))
        self.assertIsNone(events.feed("data:  1}"))
        self.assertEqual(events.feed(""), ('{"a":\n 1}', False))

    def test_a_port_nobody_listens_on_is_an_os_error(self):
        port = self.server.port
        self.server.close()
        with self.assertRaises(OSError):
            kc.Client.connect_http(f"http://127.0.0.1:{port}", member="w-1", token=TOKEN, connect_timeout=2)

    def test_close_ends_the_session_and_answers_zero(self):
        c = self.connect()
        self.assertEqual(c.close(), 0)
        deadline = time.monotonic() + WAIT
        while self.server.sessions and time.monotonic() < deadline:
            self.server.drop_streams()
            time.sleep(0.01)
        self.assertEqual(self.server.sessions, {})
        self.assertEqual(self.server.opened, 1)  # a close is not a reconnect
        self.assertEqual(c.close(), 0)

    def test_ack_after_close_is_a_protocol_error_and_is_not_posted(self):
        c = self.connect()
        c.close()
        before = len(self.server.requests)
        with self.assertRaises(kc.ProtocolError) as cm:
            c.ack("lobby", 1)
        self.assertEqual(str(cm.exception), "the session is closed")
        self.assertEqual(len(self.server.requests), before)

    def test_close_during_a_reconnect_keeps_no_stream_and_resubscribes_nothing(self):
        c = self.connect()
        c.subscribe("lobby", 0)
        self.server.gate = threading.Event()
        self.addCleanup(self.server.gate.set)
        self.server.drop_streams()
        self.assertTrue(self.server.held.wait(WAIT))
        closer = threading.Thread(target=c.close, daemon=True)
        closer.start()
        deadline = time.monotonic() + WAIT
        while not c._http.closed and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertTrue(c._http.closed)
        self.server.gate.set()  # the server answers the reconnect only after the close
        c._pumper.join(WAIT)
        closer.join(WAIT)
        self.assertFalse(c._pumper.is_alive())
        self.assertIsNone(c._http._conn)
        self.assertEqual(len(self.server.subscribes()), 1)

    def subscribed_with_long_deadlines(self, **kw):
        c = self.connect(connect_timeout=HOLD, **kw)
        c.subscribe("lobby", 0)
        return c

    def drop_and_wait_for_the_held_request(self):
        self.server.drop_streams()
        self.assertTrue(self.server.held.wait(WAIT))

    def close_ends_the_reader(self, c):
        """The reader has ended by the time close() returns, though no deadline or wait of the client has passed (#2476)."""
        self.assertEqual(c.close(), 0)
        self.assertFalse(c._pumper.is_alive(), "close() returned with the reader still waiting")

    def test_close_ends_a_stream_request_that_is_not_answered(self):
        c = self.subscribed_with_long_deadlines()
        self.server.on_get = "hold"
        self.drop_and_wait_for_the_held_request()
        self.close_ends_the_reader(c)
        self.assertTrue(self.server.dropped.wait(WAIT))

    def test_close_ends_the_wait_between_two_reconnect_attempts(self):
        c = self.subscribed_with_long_deadlines(reconnect_delay=HOLD)
        self.server.on_get = "refuse"
        self.drop_and_wait_for_the_held_request()
        self.assertTrue(self.server.dropped.wait(WAIT))  # the refused attempt is over: the wait is next
        self.close_ends_the_reader(c)
        self.assertEqual(sum(1 for r in self.server.requests if r[0] == "GET"), 2)

    def test_close_ends_a_resubscribe_that_is_not_answered(self):
        c = self.subscribed_with_long_deadlines()
        self.server.hold_posts = True
        self.drop_and_wait_for_the_held_request()
        self.close_ends_the_reader(c)
        self.assertTrue(self.server.dropped.wait(WAIT))


class RealServer(unittest.TestCase):
    """The refusal path against the real `klatch-server http`: every failure is one 401 and the library says so."""

    @unittest.skipUnless(os.path.exists(SERVER_BIN), "klatch-server is not built")
    def test_a_credential_the_store_does_not_know_is_identity_refused(self):
        home = tempfile.mkdtemp(prefix="klatch-http-")
        log = open_log()
        env = {"PATH": "/usr/bin:/bin", "HOME": home, "KLATCH_HOME": home, "KLATCH_KEY_DIR": os.path.join(home, "keys")}
        proc = subprocess.Popen([SERVER_BIN, "http", "--listen", "127.0.0.1:0"], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=log)
        self.addCleanup(shutil.rmtree, home, True)
        self.addCleanup(proc.wait)
        self.addCleanup(proc.send_signal, signal.SIGKILL)
        port = int(await_line(proc, log, r"http listening on 127\.0\.0\.1:(\d+) [^\n]*\n", "the server").group(1))
        with self.assertRaises(kc.ApiError) as ctx:
            kc.Client.connect_http(f"http://127.0.0.1:{port}", member="w-1", token="not-a-live-token", connect_timeout=10)
        self.assertEqual(ctx.exception.code, "identity.refused")
        self.assertNotIn("not-a-live-token", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()
