"""Characterisation tests for the socket and stdio paths of the Python client (#1443).

They run against a small in-process server on a Unix socket that speaks the wire of the klatch-server daemon (a hello,
then one answer per request line), and against a tiny fake gateway process for stdio. They pin what the client does
today: the request framing, how a request skips the frames that are not its answer, what `identify` changes, and what
`close` does, so the internals can be reorganised without a change in behaviour. The real daemon is exercised by
`ConformanceOverSocket` in test_conformance.py. Every wait has a deadline.
"""
import json
import os
import shutil
import signal
import socket
import sys
import tempfile
import threading
import time
import unittest

import klatch_client as kc

HELLO = {"type": "hello", "member": "m-1", "attribution": "typed", "clearance": "public"}


def frame_line(frame):
    return (json.dumps({"v": 1, **frame}, separators=(",", ":")) + "\n").encode()


def ok(rid, result=None):
    return {"type": "response", "id": rid, "ok": True, **({} if result is None else {"result": result})}


def default_answer(frame):
    return [ok(frame["id"], {})]


def read_lines(conn):
    """The newline-terminated lines the peer sends, until it ends its side."""
    buf = b""
    while True:
        data = conn.recv(4096)
        if not data:
            return
        buf += data
        while b"\n" in buf:
            line, buf = buf.split(b"\n", 1)
            yield line.decode()


class FakeDaemon:
    """A daemon on a Unix socket: sends `hello`, records every line it is sent, answers each request with `answer`
    (a function of the request frame returning the list of frames, or raw byte lines, to send back)."""

    def __init__(self, answer=default_answer, hello=HELLO):
        self.dir = tempfile.mkdtemp(prefix="kc-", dir="/tmp")
        self.path = os.path.join(self.dir, "d.sock")
        self.answer, self.hello = answer, hello
        self.received = []  # raw lines, as sent by the client
        self.eof = threading.Event()
        self.conns = []
        self.srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.srv.bind(self.path)
        self.srv.listen(4)
        self.thread = threading.Thread(target=self._serve, daemon=True)
        self.thread.start()

    def _serve(self):
        while True:
            try:
                conn, _ = self.srv.accept()
            except OSError:
                return
            self.conns.append(conn)
            threading.Thread(target=self._session, args=(conn,), daemon=True).start()

    def _session(self, conn):
        if self.hello is not None:
            conn.sendall(frame_line(self.hello))
        try:
            for line in read_lines(conn):
                self.received.append(line)
                self._answer_line(conn, line)
        except OSError:
            pass
        self.eof.set()
        try:
            conn.close()
        except OSError:
            pass

    def _answer_line(self, conn, line):
        frame = json.loads(line)
        if frame.get("type") != "request":
            return
        for out in self.answer(frame):
            conn.sendall(out if isinstance(out, bytes) else frame_line(out))

    def frames(self):
        return [json.loads(line) for line in self.received]

    def drop_clients(self):
        for conn in self.conns:
            try:
                conn.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def stop(self):
        self.srv.close()
        for conn in self.conns:
            conn.close()
        shutil.rmtree(self.dir, ignore_errors=True)


class SocketCase(unittest.TestCase):
    def serve(self, **kw):
        d = FakeDaemon(**kw)
        self.addCleanup(d.stop)
        return d

    def connect(self, d, **kw):
        c = kc.Client.connect_socket(d.path, **kw)
        self.addCleanup(c.close)
        return c


class ConnectSocket(SocketCase):
    def test_no_identity_sends_no_identify_and_takes_the_hello(self):
        d = self.serve()
        c = self.connect(d)
        self.assertEqual((c.member, c.attribution, c.clearance), ("m-1", "typed", "public"))
        self.assertEqual(d.received, [])

    def test_a_name_is_identified_first_and_the_answer_replaces_member_and_attribution(self):
        d = self.serve(answer=lambda f: [ok(f["id"], {"member": "alice", "attribution": "unattributed"})])
        c = self.connect(d, name="alice")
        self.assertEqual((c.member, c.attribution, c.clearance), ("alice", "unattributed", "public"))
        self.assertEqual(
            d.received, ['{"v":1,"type":"request","id":"c1","method":"identify","params":{"name":"alice"}}']
        )

    def test_a_member_and_token_are_identified_as_such(self):
        d = self.serve(answer=lambda f: [ok(f["id"], {"member": "w-1", "attribution": "verified"})])
        c = self.connect(d, member="w-1", token="tok")
        self.assertEqual((c.member, c.attribution), ("w-1", "verified"))
        self.assertEqual(d.frames()[0]["params"], {"member": "w-1", "token": "tok"})

    def test_an_answer_without_member_or_attribution_keeps_the_hello_values(self):
        d = self.serve(answer=lambda f: [ok(f["id"], {})])
        c = self.connect(d, name="alice")
        self.assertEqual((c.member, c.attribution), ("m-1", "typed"))

    def test_bad_identity_arguments_raise_value_error_before_any_connect(self):
        nobody = os.path.join(tempfile.gettempdir(), "kc-no-such.sock")
        for kw, text in (
            ({"name": "a", "member": "w"}, "not both"),
            ({"name": "a", "token": "t"}, "not both"),
            ({"member": "w"}, "a member and a token"),
            ({"token": "t"}, "a member and a token"),
        ):
            with self.subTest(kw=kw):
                with self.assertRaises(ValueError) as cm:
                    kc.Client.connect_socket(nobody, **kw)
                self.assertIn(text, str(cm.exception))

    def test_a_path_nobody_listens_on_is_an_os_error(self):
        d = self.serve()
        with self.assertRaises(OSError):
            kc.Client.connect_socket(os.path.join(d.dir, "nobody.sock"))

    def test_a_refused_identity_raises_api_error_and_closes_the_socket(self):
        def refuse(f):
            return [{"type": "response", "id": f["id"], "ok": False, "error": {"code": "identity.refused", "message": "no"}}]

        d = self.serve(answer=refuse)
        with self.assertRaises(kc.ApiError) as cm:
            kc.Client.connect_socket(d.path, name="mallory")
        self.assertEqual((cm.exception.code, cm.exception.message), ("identity.refused", "no"))
        self.assertTrue(d.eof.wait(5), "the client closed its socket")

    def test_a_first_frame_that_is_not_hello_is_a_protocol_error(self):
        d = self.serve(hello={"type": "heartbeat"})
        with self.assertRaises(kc.ProtocolError):
            kc.Client.connect_socket(d.path)
        self.assertTrue(d.eof.wait(5), "the client closed its socket when the hello was not a hello (#1469)")

    def test_a_gateway_that_never_says_hello_is_not_waited_on_forever_when_it_closes(self):
        d = self.serve(hello=None)
        threading.Timer(0.3, d.drop_clients).start()
        with self.assertRaises(kc.ProtocolError):
            kc.Client.connect_socket(d.path)


class Request(SocketCase):
    def test_framing_is_compact_json_with_version_type_id_method_params_and_ids_count_up(self):
        d = self.serve()
        c = self.connect(d)
        self.assertEqual(c.request("who", room="lobby"), {})
        self.assertEqual(c.request("join", room="r2"), {})
        self.assertEqual(
            d.received,
            [
                '{"v":1,"type":"request","id":"c1","method":"who","params":{"room":"lobby"}}',
                '{"v":1,"type":"request","id":"c2","method":"join","params":{"room":"r2"}}',
            ],
        )

    def test_a_response_without_a_result_is_an_empty_dict(self):
        c = self.connect(self.serve(answer=lambda f: [ok(f["id"])]))
        self.assertEqual(c.request("prune"), {})

    def test_a_result_is_returned_as_is(self):
        c = self.connect(self.serve(answer=lambda f: [ok(f["id"], {"head": 7})]))
        self.assertEqual(c.request("subscribe", room="r"), {"head": 7})

    def test_an_error_response_is_an_api_error_with_code_and_message(self):
        def fail(f):
            return [{"type": "response", "id": f["id"], "ok": False, "error": {"code": "refused", "message": "rule x"}}]

        c = self.connect(self.serve(answer=fail))
        with self.assertRaises(kc.ApiError) as cm:
            c.request("post", room="r", body="b")
        self.assertEqual((cm.exception.code, cm.exception.message, str(cm.exception)), ("refused", "rule x", "refused: rule x"))
        self.assertEqual(cm.exception.refusals, [])

    def test_an_error_response_without_a_code_is_backend(self):
        c = self.connect(self.serve(answer=lambda f: [{"type": "response", "id": f["id"], "ok": False}]))
        with self.assertRaises(kc.ApiError) as cm:
            c.request("x")
        self.assertEqual((cm.exception.code, cm.exception.message), ("backend", ""))

    def test_refusal_frames_before_the_answer_ride_on_the_api_error_and_are_reset_per_request(self):
        refusal = {"type": "refusal", "rule": "scope", "why": "w"}

        def answer(f):
            if f["method"] == "bad":
                return [refusal, {"type": "response", "id": f["id"], "ok": False, "error": {"code": "refused", "message": "m"}}]
            return [ok(f["id"], {})]

        c = self.connect(self.serve(answer=answer))
        with self.assertRaises(kc.ApiError) as cm:
            c.request("bad")
        self.assertEqual([r["rule"] for r in cm.exception.refusals], ["scope"])
        self.assertEqual([r["rule"] for r in c.refusals], ["scope"])
        c.request("fine")
        self.assertEqual(c.refusals, [])

    def test_frames_that_arrive_meanwhile_are_kept_and_noise_is_dropped(self):
        msg = {"type": "message", "room": "r", "seq": 1, "body": "hi"}

        def answer(f):
            return [
                b"\n",
                b"this is not json\n",
                {"type": "heartbeat"},
                {"type": "never-heard-of-it", "extra": 1},
                {"type": "response", "id": "someone-else", "ok": True, "result": {"wrong": True}},
                msg,
                {"type": "caught_up", "room": "r", "head": 1},
                ok(f["id"], {"head": 1}),
            ]

        c = self.connect(self.serve(answer=answer))
        self.assertEqual(c.request("subscribe", room="r", from_seq=0), {"head": 1})
        got = c.collect()
        self.assertEqual(got["messages"], [{"v": 1, **msg}])
        self.assertEqual(got["caught_up"], {"v": 1, "type": "caught_up", "room": "r", "head": 1})
        self.assertEqual(c.collect()["messages"], [])

    def test_a_gateway_that_closes_without_answering_is_a_protocol_error(self):
        d = self.serve(answer=lambda f: [])
        c = self.connect(d)
        threading.Timer(0.3, d.drop_clients).start()
        with self.assertRaises(kc.ProtocolError) as cm:
            c.request("who", room="r")
        self.assertEqual(str(cm.exception), "the gateway closed the session or did not answer")

    def test_a_version_two_frame_surfaces_nothing_to_the_caller_and_does_not_break_the_stream(self):
        def answer(f):
            return [b'{"v":2,"type":"message"}\n', ok(f["id"], {"fine": True})]

        c = self.connect(self.serve(answer=answer))
        self.assertEqual(c.request("who", room="r"), {"fine": True})

    def test_a_request_after_close_is_a_protocol_error_and_nothing_is_sent(self):
        d = self.serve()
        c = self.connect(d)
        c.close()
        with self.assertRaises(kc.ProtocolError) as cm:
            c.request("who", room="r")
        self.assertEqual(str(cm.exception), "the session is closed")
        self.assertEqual(d.received, [])


class Methods(SocketCase):
    """What each method puts on the wire: an omitted optional is left out, a given one is kept."""

    def wire(self, call, result=None):
        d = self.serve(answer=lambda f: [ok(f["id"], result if result is not None else {})])
        c = self.connect(d)
        call(c)
        return d.frames()[-1]

    def review_item(self, **over):
        item = {"id": 4, "room": "vault", "seq": 2, "to_label": "public", "to_room": "open", "reason": "crossing", "text": "the plan"}
        item.update(over)
        return item

    def test_review_next_returns_the_item_with_its_target_room_and_label(self):
        item = self.review_item()
        d = self.serve(answer=lambda f: [ok(f["id"], {"item": item})])
        got = self.connect(d).review_next()
        self.assertEqual(d.frames()[-1]["method"], "review_next")
        self.assertEqual(got, item)
        self.assertEqual((got["to_room"], got["to_label"]), ("open", "public"))

    def test_review_next_is_none_when_nothing_waits(self):
        d = self.serve(answer=lambda f: [ok(f["id"], {"item": None})])
        self.assertIsNone(self.connect(d).review_next())

    def test_an_item_without_to_room_from_an_older_server_reads_as_an_empty_one(self):
        item = self.review_item()
        del item["to_room"]
        d = self.serve(answer=lambda f: [ok(f["id"], {"item": item})])
        got = self.connect(d).review_next()
        self.assertEqual((got["id"], got["text"]), (4, "the plan"))
        self.assertEqual(got.get("to_room", ""), "")

    def test_post_keeps_only_the_given_optionals_in_a_fixed_order(self):
        f = self.wire(lambda c: c.post("lobby", "seeking: x", label="L", scope="s", refs=[{"kind": "pr", "value": "1"}]))
        self.assertEqual(f["method"], "post")
        self.assertEqual(list(f["params"]), ["room", "body", "label", "scope", "refs"])
        f = self.wire(lambda c: c.post("lobby", "b"))
        self.assertEqual(f["params"], {"room": "lobby", "body": "b"})
        f = self.wire(lambda c: c.post("lobby", "b", kind="k", payload="p"))
        self.assertEqual(list(f["params"]), ["room", "body", "kind", "payload"])

    def test_post_keeps_a_falsey_optional_that_is_not_none(self):
        f = self.wire(lambda c: c.post("lobby", "b", label="", refs=[]))
        self.assertEqual(f["params"], {"room": "lobby", "body": "b", "label": "", "refs": []})

    def test_dm_history_claim_release_and_review_verdict_leave_out_none(self):
        self.assertEqual(self.wire(lambda c: c.dm("bob", "hi"))["params"], {"to": "bob", "body": "hi"})
        self.assertEqual(self.wire(lambda c: c.dm("bob", "hi", label="L"))["params"], {"to": "bob", "body": "hi", "label": "L"})
        h = self.wire(lambda c: c.history("r"), {"messages": []})
        self.assertEqual(h["params"], {"room": "r"})
        h = self.wire(lambda c: c.history("r", last=5, since=2), {"messages": []})
        self.assertEqual(list(h["params"]), ["room", "last", "since"])
        self.assertEqual(self.wire(lambda c: c.claim("r", "a/b"))["params"], {"room": "r", "path": "a/b"})
        f = self.wire(lambda c: c.claim("r", "a/b", ttl=0, reason="x", shared=False))
        self.assertEqual(f["params"], {"room": "r", "path": "a/b", "ttl": 0, "reason": "x", "shared": False})
        self.assertEqual(self.wire(lambda c: c.release("r", "p"))["params"], {"room": "r", "path": "p"})
        self.assertEqual(self.wire(lambda c: c.release("r", "p", note="n"))["params"], {"room": "r", "path": "p", "note": "n"})
        f = self.wire(lambda c: c.review_verdict(3, "deny", reason="r"))
        self.assertEqual(f["params"], {"id": 3, "verdict": "deny", "reason": "r"})

    def test_history_defaults_more_and_read_peek_and_mute_and_role_act(self):
        d = self.serve(answer=lambda f: [ok(f["id"], {"messages": [1]})])
        c = self.connect(d)
        self.assertEqual(c.history("r"), {"messages": [1], "more": 0})
        self.assertEqual(c.read("r"), [1])
        self.assertEqual(d.frames()[-1]["params"], {"room": "r", "peek": False})
        c.mute("r", muted=0)
        self.assertEqual(d.frames()[-1]["params"], {"room": "r", "muted": False})
        c.role_act("close", room="r")
        self.assertEqual(d.frames()[-1]["params"], {"act": "close", "room": "r"})

    def test_read_sends_max_messages_and_max_bytes_only_when_given(self):
        f = self.wire(lambda c: c.read("r"), {"messages": []})
        self.assertEqual(f["params"], {"room": "r", "peek": False})
        f = self.wire(lambda c: c.read("r", True, max_messages=3, max_bytes=2000), {"messages": []})
        self.assertEqual(list(f["params"]), ["room", "peek", "max_messages", "max_bytes"])
        self.assertEqual(f["params"], {"room": "r", "peek": True, "max_messages": 3, "max_bytes": 2000})
        f = self.wire(lambda c: c.read("r", max_messages=0), {"messages": []})
        self.assertEqual(f["params"], {"room": "r", "peek": False, "max_messages": 0})

    def test_read_bounded_answers_the_messages_omitted_and_by_importance(self):
        d = self.serve(answer=lambda f: [ok(f["id"], {"messages": [1], "omitted": 4, "by_importance": True})])
        c = self.connect(d)
        self.assertEqual(c.read("r", max_messages=1), [1])
        self.assertEqual(
            c.read_bounded("r", max_messages=1), {"messages": [1], "omitted": 4, "by_importance": True}
        )
        self.assertEqual(d.frames()[-1]["params"], {"room": "r", "peek": False, "max_messages": 1})

    def test_read_bounded_without_a_bound_has_no_omitted_and_no_by_importance(self):
        d = self.serve(answer=lambda f: [ok(f["id"], {"messages": [1]})])
        c = self.connect(d)
        self.assertEqual(c.read_bounded("r", peek=True), {"messages": [1], "omitted": None, "by_importance": False})
        self.assertEqual(d.frames()[-1]["params"], {"room": "r", "peek": True})

    def test_a_bound_the_server_refuses_is_an_api_error_and_was_sent_as_given(self):
        def fail(f):
            return [{"type": "response", "id": f["id"], "ok": False, "error": {"code": "bad_params", "message": "max_messages"}}]

        d = self.serve(answer=fail)
        c = self.connect(d)
        with self.assertRaises(kc.ApiError) as cm:
            c.read("r", max_messages=-1)
        self.assertEqual(cm.exception.code, "bad_params")
        self.assertEqual(d.frames()[-1]["params"]["max_messages"], -1)

    def test_ack_is_a_frame_not_a_request_and_waits_for_no_answer(self):
        d = self.serve()
        c = self.connect(d)
        c.ack("r", 4)
        c.request("who", room="r")
        self.assertEqual(d.received[0], '{"v":1,"type":"ack","room":"r","seq":4}')

    def test_mute_sends_a_json_boolean_whatever_truthy_value_it_is_given(self):
        d = self.serve()
        c = self.connect(d)
        c.mute("r", muted=0)
        c.mute("r", muted="yes")
        self.assertEqual(d.received[-2:], [
            '{"v":1,"type":"request","id":"c1","method":"mute","params":{"room":"r","muted":false}}',
            '{"v":1,"type":"request","id":"c2","method":"mute","params":{"room":"r","muted":true}}',
        ])


class DecodeFrame(unittest.TestCase):
    def test_only_the_integer_one_is_version_one(self):
        for v in ("true", "1.0", '"1"', "2", "null"):
            with self.assertRaises(kc.ProtocolError, msg=v) as cm:
                kc.decode_server_frame(f'{{"v":{v},"type":"hello"}}')
            self.assertIn("is not supported; this client speaks 1", str(cm.exception))

    def test_a_frame_without_a_string_type_is_a_protocol_error(self):
        for line in ('{"v":1}', '{"v":1,"type":5}', '{"v":1,"type":null}'):
            with self.assertRaises(kc.ProtocolError, msg=line) as cm:
                kc.decode_server_frame(line)
            self.assertEqual(str(cm.exception), "a frame has a type")


class JunkFirstDaemon(FakeDaemon):
    """A daemon whose first line is not a frame at all, with a good hello after it."""

    def _session(self, conn):
        conn.sendall(b"not a frame\n")
        super()._session(conn)


class HelloFailure(unittest.TestCase):
    """What the ProtocolError says arrived instead of hello (#3334): the kind of thing only, never its words."""

    def test_it_names_what_arrived(self):
        for frame, timed_out, got in (
            (None, True, "nothing in 10 s"),
            (None, False, "the end of the stream"),
            ({"type": "_error", "error": "SECRET"}, False, "a line that is not a frame"),
            ({"type": "response", "error": {"message": "SECRET"}}, False, "a response frame"),
            ({"type": "SECRET words"}, False, "a frame of another type"),
            ({"type": "x" * 33}, False, "a frame of another type"),
            ({"type": ["SECRET"]}, False, "a frame of another type"),
        ):
            with self.subTest(got=got):
                self.assertEqual(kc._not_hello(frame, timed_out), "the first frame is hello: got " + got)


class FirstLine(unittest.TestCase):
    def test_a_line_that_is_not_a_frame_before_the_hello_is_a_protocol_error(self):
        d = JunkFirstDaemon()
        self.addCleanup(d.stop)
        with self.assertRaises(kc.ProtocolError) as cm:
            kc.Client.connect_socket(d.path)
        self.assertEqual(str(cm.exception), "the first frame is hello: got a line that is not a frame")


def caught(room, seq=0):
    return {"type": "caught_up", "room": room, "seq": seq}


def dropped(room):
    return {"type": "refusal", "room": room, "rule": "stream.backend", "reason": "store failed"}


def said(room, seq):
    return {"type": "message", "room": room, "seq": seq, "body": "x"}


class Stream(SocketCase):
    def test_subscribe_returns_the_head_and_collect_waits_for_caught_up(self):
        m1 = {"type": "message", "room": "r", "seq": 1, "body": "a"}
        m2 = {"type": "message", "room": "r", "seq": 2, "body": "b"}

        def answer(f):
            if f["method"] == "subscribe":
                return [ok(f["id"], {"head": 2}), m1, m2, {"type": "caught_up", "room": "r", "head": 2}]
            return [ok(f["id"], {})]

        c = self.connect(self.serve(answer=answer))
        self.assertEqual(c.subscribe("r"), 2)
        got = c.collect(until_caught_up=True, timeout=5)
        self.assertEqual([m["seq"] for m in got["messages"]], [1, 2])
        self.assertEqual(got["caught_up"]["head"], 2)

    def test_collect_without_waiting_returns_what_is_there_and_none_for_caught_up(self):
        c = self.connect(self.serve())
        self.assertEqual(c.collect(), {"messages": [], "caught_up": None})

    def test_collect_until_caught_up_gives_up_at_the_deadline(self):
        c = self.connect(self.serve())
        self.assertEqual(c.collect(until_caught_up=True, timeout=0.2), {"messages": [], "caught_up": None})

    def test_subscribe_forgets_an_earlier_caught_up_of_that_room(self):
        def answer(f):
            if f["method"] == "subscribe":
                return [ok(f["id"], {"head": 0}), {"type": "caught_up", "room": "r", "head": 0}]
            return [ok(f["id"], {})]

        c = self.connect(self.serve(answer=answer))
        c.subscribe("r")
        self.assertIsNotNone(c.collect(until_caught_up=True, timeout=5)["caught_up"])
        c._caught_up.clear()
        c.subscribe("r")
        self.assertIsNotNone(c.collect(until_caught_up=True, timeout=5)["caught_up"])

    def scripted(self, *answers):
        """A client whose n-th request is answered with `answers[n]` (frames after the `ok`, or before it for those in a
        `("before", frame)` pair). Each answer is sent from one request, so the order on the wire is fixed."""
        left = list(answers)

        def answer(f):
            frames = left.pop(0)
            before = [x[1] for x in frames if isinstance(x, tuple)]
            return [*before, ok(f["id"], {"head": 0}), *[x for x in frames if not isinstance(x, tuple)]]

        return self.connect(self.serve(answer=answer))

    def test_collect_waits_for_a_room_subscribed_after_another_caught_up(self):
        c = self.scripted([caught("a")], [said("b", 1), caught("b")])
        c.subscribe("a")
        self.assertEqual(c.collect(until_caught_up=True, timeout=5)["caught_up"]["room"], "a")
        c.subscribe("b")
        got = c.collect(until_caught_up=True, timeout=5)
        self.assertEqual([m["room"] for m in got["messages"]], ["b"])
        self.assertEqual(got["caught_up"]["room"], "b")

    def test_collect_waits_for_every_room_subscribed(self):
        c = self.scripted([], [caught("a"), said("b", 1), caught("b")])
        c.subscribe("a")
        c.subscribe("b")
        got = c.collect(until_caught_up=True, timeout=5)
        self.assertEqual([m["room"] for m in got["messages"]], ["b"])
        self.assertEqual(got["caught_up"]["room"], "b")

    def test_caught_up_is_none_while_a_subscribed_room_is_still_replaying(self):
        c = self.scripted([caught("a")], [])
        c.subscribe("a")
        c.collect(until_caught_up=True, timeout=5)
        c.subscribe("b")
        self.assertIsNone(c.collect()["caught_up"])
        self.assertIsNone(c.collect(until_caught_up=True, timeout=0.2)["caught_up"])

    def test_a_mark_of_the_replaced_stream_does_not_end_the_wait_after_a_resubscribe(self):
        c = self.scripted([], [("before", caught("r", 1)), said("r", 2), caught("r", 2)])
        c.subscribe("r")
        c.subscribe("r")
        got = c.collect(until_caught_up=True, timeout=5)
        self.assertEqual([m["seq"] for m in got["messages"]], [2])
        self.assertEqual(got["caught_up"]["seq"], 2)

    def test_a_stream_refusal_naming_a_room_ends_the_wait_for_it_and_is_reported(self):
        c = self.scripted([caught("a")], [dropped("b")])
        c.subscribe("a")
        c.subscribe("b")
        started = time.monotonic()
        got = c.collect(until_caught_up=True, timeout=5)
        self.assertLess(time.monotonic() - started, 4, "the wait ended with the refusal")
        self.assertIsNone(got["caught_up"], "a room never caught up")
        self.assertEqual(c.ended_rooms(), ["b"])
        self.assertEqual(c.refusals[-1]["room"], "b")

    def test_last_frame_age_grows_while_silent_and_resets_on_a_heartbeat(self):
        c = self.scripted([{"type": "heartbeat"}])
        self.assertLess(c.last_frame_age(), 5)
        time.sleep(0.4)
        self.assertGreaterEqual(c.last_frame_age(), 0.4, "nothing arrived, so the age grew")
        c.subscribe("a")  # the answer carries a heartbeat after its ok
        time.sleep(0.1)
        self.assertLess(c.last_frame_age(), 0.35, "a frame arrived, so the age restarted")

    def test_a_refusal_without_a_room_ends_no_wait(self):
        c = self.scripted([{"type": "refusal", "rule": "stream.backend", "reason": "x"}, caught("a")])
        c.subscribe("a")
        self.assertEqual(c.collect(until_caught_up=True, timeout=5)["caught_up"]["room"], "a")
        self.assertEqual(c.ended_rooms(), [])

    def test_subscribe_and_unsubscribe_clear_the_ended_mark_of_a_room(self):
        c = self.scripted([dropped("b")], [caught("b", 4)], [dropped("c")], [])
        c.subscribe("b")
        c.collect(until_caught_up=True, timeout=5)
        self.assertEqual(c.ended_rooms(), ["b"])
        c.subscribe("b")
        self.assertEqual(c.ended_rooms(), [])
        self.assertEqual(c.collect(until_caught_up=True, timeout=5)["caught_up"]["seq"], 4)
        c.subscribe("c")
        c.collect(until_caught_up=True, timeout=5)
        self.assertEqual(c.ended_rooms(), ["c"])
        c.unsubscribe("c")
        self.assertEqual(c.ended_rooms(), [])

    def test_collect_does_not_wait_for_a_room_that_was_unsubscribed(self):
        c = self.scripted([], [], [caught("b")])
        c.subscribe("a")
        c.unsubscribe("a")
        c.subscribe("b")
        self.assertEqual(c.collect(until_caught_up=True, timeout=5)["caught_up"]["room"], "b")

    def test_a_refused_subscribe_leaves_nothing_to_wait_for(self):
        refused = {"type": "response", "ok": False, "error": {"code": "not_found", "message": "m"}}

        def answer(f):
            if f["params"]["room"] == "no":
                return [{**refused, "id": f["id"]}]
            return [ok(f["id"], {"head": 0}), caught("a")]

        c = self.connect(self.serve(answer=answer))
        c.subscribe("a")
        c.collect(until_caught_up=True, timeout=5)
        with self.assertRaises(kc.ApiError):
            c.subscribe("no")
        self.assertEqual(c.collect(until_caught_up=True, timeout=5)["caught_up"]["room"], "a")

    def test_next_message_pops_in_order_and_is_none_on_timeout(self):
        def answer(f):
            msgs = [{"type": "message", "room": "r", "seq": n, "body": str(n)} for n in (1, 2)]
            return [ok(f["id"], {"head": 2}), *msgs]

        c = self.connect(self.serve(answer=answer))
        c.subscribe("r")
        self.assertEqual(c.next_message(timeout=5)["seq"], 1)
        self.assertEqual(c.next_message(timeout=5)["seq"], 2)
        self.assertIsNone(c.next_message(timeout=0.2))



class SessionEnd(SocketCase):
    """A session that ended is not a quiet room (#2412): `None` means a timeout and nothing else."""

    def gone(self):
        d = self.serve()
        c = self.connect(d)
        d.drop_clients()
        return c

    def assert_gone(self, call):
        with self.assertRaisesRegex(kc.ProtocolError, "the gateway closed the session"):
            call()

    def test_next_message_raises_when_the_gateway_has_gone_and_every_time_after(self):
        c = self.gone()
        self.assert_gone(lambda: c.next_message(timeout=5))
        started = time.monotonic()
        self.assert_gone(lambda: c.next_message(timeout=20))
        self.assertLess(time.monotonic() - started, 5)

    def test_collect_until_caught_up_raises_when_the_gateway_has_gone(self):
        c = self.gone()
        self.assert_gone(lambda: c.collect(until_caught_up=True, timeout=5))
        self.assert_gone(lambda: c.collect(until_caught_up=True, timeout=5))

    def test_a_request_after_the_end_was_seen_raises_at_once(self):
        c = self.gone()
        self.assert_gone(lambda: c.next_message(timeout=5))
        started = time.monotonic()
        with self.assertRaises(kc.ProtocolError):
            c.request("who", room="r")
        self.assertLess(time.monotonic() - started, 5)

    def ending_with_messages(self):
        """A client that has the answer to `subscribe`, then two messages, then the end of the session."""
        msgs = [{"type": "message", "room": "r", "seq": n, "body": str(n)} for n in (1, 2)]
        # one write: the client cannot have the answer, and the test drop the session, before the messages are sent (#2462)
        d = self.serve(answer=lambda f: [b"".join(map(frame_line, [ok(f["id"], {"head": 2}), *msgs]))])
        c = self.connect(d)
        c.subscribe("r")
        d.drop_clients()
        return c

    def test_messages_that_arrived_before_the_end_are_delivered_first(self):
        c = self.ending_with_messages()
        self.assertEqual([c.next_message(timeout=5)["seq"] for _ in range(2)], [1, 2])
        self.assert_gone(lambda: c.next_message(timeout=5))

    def test_a_collect_that_raised_keeps_the_messages_for_the_next_one(self):
        c = self.ending_with_messages()
        self.assert_gone(lambda: c.collect(until_caught_up=True, timeout=5))
        self.assertEqual([m["seq"] for m in c.collect()["messages"]], [1, 2])

    def test_next_message_after_close_says_the_session_is_closed(self):
        c = self.connect(self.serve())
        c.close()
        with self.assertRaisesRegex(kc.ProtocolError, "the session is closed"):
            c.next_message(timeout=5)

    def test_a_reader_that_dies_of_an_unexpected_error_ends_the_session(self):
        old = threading.excepthook
        threading.excepthook = lambda args: None
        self.addCleanup(setattr, threading, "excepthook", old)

        def lines():
            yield frame_line(HELLO).decode()
            raise RuntimeError("boom")

        c = kc.Client.__new__(kc.Client)
        c._start(lines(), None, proc=None)
        self.assert_gone(lambda: c.next_message(timeout=5))


class CloseSocket(SocketCase):
    def test_close_ends_the_write_side_so_the_daemon_sees_eof_and_answers_zero(self):
        d = self.serve()
        c = kc.Client.connect_socket(d.path)
        self.assertEqual(c.close(), 0)
        self.assertTrue(d.eof.wait(5))

    def test_close_twice_is_harmless_and_answers_zero_again(self):
        c = kc.Client.connect_socket(self.serve().path)
        self.assertEqual(c.close(), 0)
        self.assertEqual(c.close(), 0)

    def test_close_returns_once_the_daemon_ends_its_side(self):
        d = self.serve()
        c = kc.Client.connect_socket(d.path)
        c.request("who", room="r")
        self.assertEqual(c.close(), 0)
        self.assertFalse(c._pumper.is_alive())

    def test_close_after_the_daemon_dropped_the_session_still_answers_zero(self):
        d = self.serve()
        c = kc.Client.connect_socket(d.path)
        d.drop_clients()
        self.assertEqual(c.close(), 0)


GATEWAY = r"""
import json, sys
def out(f):
    sys.stdout.write(json.dumps({"v": 1, **f}, separators=(",", ":")) + "\n"); sys.stdout.flush()
out({"type": "hello", "member": "p-1", "attribution": "session", "clearance": "public"})
for line in sys.stdin:
    f = json.loads(line)
    out({"type": "response", "id": f["id"], "ok": True, "result": {"method": f["method"], "args": sys.argv[1:]}})
sys.exit(3)
"""


class Stdio(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="kc-gw-")
        self.addCleanup(shutil.rmtree, self.dir, True)
        self.script = os.path.join(self.dir, "gateway.py")
        with open(self.script, "w") as f:
            f.write(GATEWAY)

    def client(self):
        return kc.Client(sys.executable, args=(self.script, "a", "b"))

    def test_the_process_hello_request_and_close_return_the_exit_code(self):
        c = self.client()
        self.assertEqual((c.member, c.attribution, c.clearance), ("p-1", "session", "public"))
        self.assertEqual(c.request("who", room="r"), {"method": "who", "args": ["a", "b"]})
        self.assertEqual(c.close(), 3)

    def test_close_twice_answers_the_same_exit_code(self):
        c = self.client()
        self.assertEqual(c.close(), 3)
        self.assertEqual(c.close(), 3)

    def test_a_process_that_exits_mid_session_is_not_a_quiet_room(self):
        with open(self.script, "w") as f:
            f.write(GATEWAY.split("for line in sys.stdin:")[0])
        c = self.client()
        self.addCleanup(c.close)
        with self.assertRaisesRegex(kc.ProtocolError, "the gateway closed the session"):
            c.next_message(timeout=10)

    def test_a_process_that_exits_at_once_fails_the_hello(self):
        with open(self.script, "w") as f:
            f.write("import sys\nsys.exit(0)\n")
        with self.assertRaises(kc.ProtocolError):
            self.client()


# A gateway for the cleanup tests (#2414). It records its pid, says `argv[2]` (a frame type) first and, unless
# `argv[3]` is "exit-on-eof", lives on after its input ends. "grandchild" leaves a process holding its output open.
STUCK = r"""
import json, os, subprocess, sys, time
pid_file, first, mode = sys.argv[1:]
pids = [os.getpid()]
if mode == "grandchild":
    pids.append(subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"]).pid)
with open(pid_file, "w") as f:
    f.write(" ".join(map(str, pids)))
sys.stdout.write(json.dumps({"v": 1, "type": first, "member": "p-1", "attribution": "session",
                             "clearance": "public"}) + "\n")
sys.stdout.flush()
sys.stdin.read()
if mode == "stay":
    time.sleep(60)
sys.exit(3)
"""


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


@unittest.skipIf(sys.platform == "win32", "signals")
class StdioChildCleanup(unittest.TestCase):
    """A failed hello leaves no child behind, and `close` never waits forever (#2414)."""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="kc-2414-")
        self.addCleanup(shutil.rmtree, self.dir, True)
        self.script = os.path.join(self.dir, "gateway.py")
        self.pid_file = os.path.join(self.dir, "pids")
        with open(self.script, "w") as f:
            f.write(STUCK)
        self.addCleanup(self.kill_started)

    def pids(self):
        with open(self.pid_file) as f:
            return [int(p) for p in f.read().split()]

    def kill_started(self):
        if os.path.exists(self.pid_file):
            for pid in self.pids():
                if alive(pid):
                    os.kill(pid, signal.SIGKILL)

    def connect(self, first, mode):
        """What connecting did within 30 seconds: the client or the error; the test fails if it still waits."""
        box = []

        def run():
            try:
                box.append(kc.Client(sys.executable, args=(self.script, self.pid_file, first, mode)))
            except Exception as e:  # noqa: BLE001 - the test asserts on it
                box.append(e)

        t = threading.Thread(target=run, daemon=True)
        t.start()
        t.join(30)
        self.assertTrue(box, "connect did not return")
        return box[0]

    def assert_failed_and_gone(self, mode):
        error = self.connect("heartbeat", mode)
        self.assertIsInstance(error, kc.ProtocolError)
        self.assertEqual(str(error), "the first frame is hello: got a heartbeat frame")
        # `error` holds the traceback and so the half-made client: no garbage collection has cleaned up for us
        self.assertFalse(alive(self.pids()[0]), "the child outlived the failed hello")

    def test_a_failed_hello_ends_a_child_that_exits_with_its_input(self):
        self.assert_failed_and_gone("exit-on-eof")

    def test_a_failed_hello_kills_a_child_that_ignores_the_end_of_its_input(self):
        self.assert_failed_and_gone("stay")

    def test_a_failed_hello_does_not_wait_for_a_grandchild_that_holds_the_output(self):
        self.assert_failed_and_gone("grandchild")

    def test_close_kills_a_child_that_ignores_the_end_of_its_input(self):
        c = self.connect("hello", "stay")
        self.assertEqual(c.close(), -signal.SIGKILL)
        self.assertFalse(alive(self.pids()[0]))

    def test_close_does_not_wait_for_a_grandchild_that_holds_the_output(self):
        c = self.connect("hello", "grandchild")
        started = time.monotonic()
        self.assertEqual(c.close(), 3)
        self.assertLess(time.monotonic() - started, 30)


if __name__ == "__main__":
    unittest.main()
