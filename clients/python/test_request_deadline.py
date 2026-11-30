"""A request ends when the gateway refuses its line, and never waits past its deadline (#1877).

The gateway answers a line it cannot read (NaN or Infinity, which `json.dumps` writes but JSON does not have, a lone
surrogate, a line over `MAX_LINE_BYTES`) with a `refusal` frame that has no `request` (rule `protocol.decode`), and never
with a `response`. Its heartbeats then keep the session busy, so a wait that restarts with every frame never ends. These
tests run against the real daemon, `klatch serve --stdio` and `klatch-server http`, and against a fake daemon that sends
nothing but heartbeats. Every call runs in a thread with its own limit, so a client that hangs fails an assertion
instead of hanging the suite.
"""
import json
import os
import threading
import time
import unittest

import klatch_client as kc
from test_conformance import BIN, ISSUE_BIN, SERVER_BIN, DaemonStore, HttpStore, Store
from test_socket import HELLO, FakeDaemon, frame_line, ok

LIMIT = 8  # seconds a call gets before the test calls it a hang; well under the gateway's 15 s heartbeat
HUNG = "hung"


def outcome(call, limit=LIMIT):
    """What `call()` did within `limit` seconds: ("ok", value), ("raised", exception), or (HUNG, None)."""
    box = []

    def run():
        try:
            box.append(("ok", call()))
        except Exception as e:  # noqa: BLE001 - the test asserts on it
            box.append(("raised", e))

    t = threading.Thread(target=run, daemon=True)
    t.start()
    t.join(limit)
    return box[0] if box else (HUNG, None)


# What each planted call sends, and a piece of its text the error must never repeat.
PLANTED = {
    "nan": (lambda c: c.request("history", room="r", limit=float("nan")), "NaN"),
    "infinity": (lambda c: c.request("history", room="r", limit=float("inf")), "Infinity"),
    "minus infinity": (lambda c: c.request("history", room="r", limit=float("-inf")), "Infinity"),
    "lone surrogate": (lambda c: c.post("r", "secret\ud800text"), "secret"),
    "over the line limit": (lambda c: c.post("r", "secret" + "é" * 300000), "secret"),
}


class RefusedLineOverARealGateway:
    """Each planted line, refused by the real gateway, ends its request with an ApiError at once."""

    store_class = Store
    planted = tuple(PLANTED)

    def setUp(self):
        self.store = self.store_class()
        self.addCleanup(self.store.close)
        self.c = self.store.client("alice")

    def assert_refused(self, name):
        call, secret = PLANTED[name]
        started = time.monotonic()
        kind, value = outcome(lambda: call(self.c))
        self.assertNotEqual(kind, HUNG, f"{name}: the request never ended")
        self.assertLess(time.monotonic() - started, 5, name)
        self.assertEqual(kind, "raised", name)
        self.assertIs(type(value), kc.ApiError, f"{name}: {value!r}")
        self.assertEqual(value.code, "protocol.decode", name)
        self.assertIn("will not answer", value.message, name)
        self.assertNotIn(secret, str(value), name)
        self.assertNotIn(secret, repr(value.refusals), name)
        self.assertEqual([r.get("rule") for r in value.refusals], ["protocol.decode"], name)
        self.assertEqual(self.c.refusals, value.refusals, name)

    def test_each_planted_line_is_refused_at_once_and_the_session_carries_on(self):
        for name in self.planted:
            with self.subTest(name):
                self.assert_refused(name)
                # the gateway carries on with the next line, and so does the client
                kind, value = outcome(lambda name=name: self.c.post("r", f"after the {name}"))
                self.assertEqual(kind, "ok", f"{name}: {value!r}")
                self.assertEqual(self.c.refusals, [])

    def test_an_ack_the_gateway_could_not_read_is_refused_locally_and_the_next_request_is_unaffected(self):
        for i, bad in enumerate((float("nan"), "x", None, -5, 1.5, float("inf"), 2**60, True, False)):
            with self.subTest(bad):
                with self.assertRaises(TypeError):
                    self.c.ack("r", bad)
                kind, value = outcome(lambda i=i: self.c.post("r", f"after ack {i}"))
                self.assertEqual(kind, "ok", f"{bad!r}: {value!r}")
                self.assertIn("seq", value)
        with self.assertRaises(TypeError) as cm:
            self.c.ack("secret\ud800", 1)
        self.assertNotIn("secret", str(cm.exception))
        with self.assertRaises(TypeError):
            self.c.ack("r" * 1_100_000, 1)
        self.assertEqual(outcome(lambda: self.c.post("r", "last"))[0], "ok")

    def test_after_a_valid_ack_a_refused_line_still_ends_the_request_at_once(self):
        self.c.post("r", "one")
        self.c.ack("r", 1)
        started = time.monotonic()
        self.assert_refused("lone surrogate")
        self.assertLess(time.monotonic() - started, 5)
        self.assertEqual(outcome(lambda: self.c.post("r", "two"))[0], "ok")

    def test_a_normal_request_still_answers(self):
        self.c.post("r", "hello")
        kind, value = outcome(lambda: self.c.history("r"))
        self.assertEqual(kind, "ok", value)
        self.assertEqual([m["body"] for m in value["messages"]], ["hello"])


# The same guards as test_conformance: CI's client job builds klatch but not klatch-server, so the daemon and HTTP cases
# skip there, and the heartbeat fake below runs everywhere with no binary.
@unittest.skipUnless(os.path.exists(BIN), "klatch is not built (cargo build -p klatch)")
class RefusedLineOverStdio(RefusedLineOverARealGateway, unittest.TestCase):
    store_class = Store


@unittest.skipUnless(os.path.exists(SERVER_BIN), "klatch-server is not built (cargo build -p klatch-server)")
class RefusedLineOverTheDaemon(RefusedLineOverARealGateway, unittest.TestCase):
    store_class = DaemonStore


@unittest.skipUnless(
    os.path.exists(SERVER_BIN) and os.path.exists(ISSUE_BIN),
    "klatch-server or the credential helper is not built (cargo build -p klatch-server --example issue_test_credential)",
)
class RefusedLineOverHttp(RefusedLineOverARealGateway, unittest.TestCase):
    """Over HTTP a body over the limit is answered 413 before the session sees it, which was already a ProtocolError
    and stays one; the other lines reach the session and are refused there."""

    store_class = HttpStore
    planted = ("nan", "infinity", "minus infinity", "lone surrogate")

    def test_a_line_over_the_limit_is_a_protocol_error_at_once(self):
        call, secret = PLANTED["over the line limit"]
        kind, value = outcome(lambda: call(self.c))
        self.assertEqual(kind, "raised", value)
        self.assertIs(type(value), kc.ProtocolError, repr(value))
        self.assertNotIn(secret, str(value))


def heartbeats(d, stop, every=0.05):
    """Send a heartbeat to every connection of `d` every `every` seconds until `stop` is set."""
    while not stop.wait(every):
        for conn in list(d.conns):
            try:
                conn.sendall(frame_line({"type": "heartbeat"}))
            except OSError:
                pass


class HeartbeatsOnly(unittest.TestCase):
    """A fake daemon that answers with nothing but heartbeats (or what `answer` says) every 50 ms."""

    def serve(self, answer=lambda f: []):
        d = FakeDaemon(answer=answer, hello=HELLO)
        self.addCleanup(d.stop)
        stop = threading.Event()
        self.addCleanup(stop.set)
        threading.Thread(target=heartbeats, args=(d, stop), daemon=True).start()
        c = kc.Client.connect_socket(d.path)
        self.addCleanup(c.close)
        return c

    def serve_daemon(self, answer=lambda f: []):
        d = FakeDaemon(answer=answer, hello=HELLO)
        self.addCleanup(d.stop)
        stop = threading.Event()
        self.addCleanup(stop.set)
        threading.Thread(target=heartbeats, args=(d, stop), daemon=True).start()
        c = kc.Client.connect_socket(d.path)
        self.addCleanup(c.close)
        return d, c

    def test_the_default_deadline_is_thirty_seconds_and_documented(self):
        self.assertEqual(kc.REQUEST_TIMEOUT, 30)
        self.assertEqual(kc.Client.request_timeout, 30)
        self.assertIn("heartbeat", kc.Client.request.__doc__)

    def test_heartbeats_do_not_extend_the_deadline(self):
        c = self.serve()
        c.request_timeout = 0.5
        started = time.monotonic()
        kind, value = outcome(lambda: c.request("history", room="r"))
        elapsed = time.monotonic() - started
        self.assertNotEqual(kind, HUNG, "heartbeats kept the request waiting")
        self.assertIs(type(value), kc.ProtocolError, repr(value))
        self.assertIn("did not answer", str(value))
        self.assertGreaterEqual(elapsed, 0.45)
        self.assertLess(elapsed, 3)

    def test_the_deadline_counts_from_the_send_not_from_the_last_frame(self):
        c = self.serve()
        c.request_timeout = 1.5
        kind, _ = outcome(lambda: c.request("x"))
        self.assertEqual(kind, "raised")
        # a second request gets its own whole deadline, not what was left of the first
        started = time.monotonic()
        outcome(lambda: c.request("y"))
        self.assertGreaterEqual(time.monotonic() - started, 1.4)

    def test_an_answer_that_comes_after_heartbeats_but_inside_the_deadline_is_returned(self):
        def late(f):
            time.sleep(0.3)
            return [ok(f["id"], {"n": 1})]

        c = self.serve(answer=late)
        c.request_timeout = 2
        self.assertEqual(outcome(lambda: c.request("x")), ("ok", {"n": 1}))

    def test_a_refusal_of_the_line_ends_the_request_with_its_rule(self):
        for rule in ("protocol.decode", "protocol.version", "frame.too_large"):
            with self.subTest(rule):
                c = self.serve(answer=lambda f, rule=rule: [{"type": "refusal", "rule": rule, "reason": "unreadable"}])
                # the refused text never comes back, with or without a binary to plant it in
                kind, value = outcome(lambda c=c: c.post("r", "secret-body"))
                self.assertEqual(kind, "raised", value)
                self.assertIs(type(value), kc.ApiError, repr(value))
                self.assertEqual(value.code, rule)
                self.assertEqual([r.get("rule") for r in value.refusals], [rule])
                self.assertEqual(c.refusals, value.refusals)
                self.assertIn("unreadable", value.message)
                self.assertNotIn("secret", str(value))

    def test_a_refusal_of_another_rule_or_naming_a_request_does_not_end_the_request(self):
        def answer(f):
            return [
                {"type": "refusal", "rule": "stream.backend", "reason": "the room went away"},
                {"type": "refusal", "request": "c9", "rule": "protocol.decode", "reason": "not this one"},
                ok(f["id"], {"n": 2}),
            ]

        c = self.serve(answer=answer)
        c.request_timeout = 2
        self.assertEqual(outcome(lambda: c.request("x")), ("ok", {"n": 2}))
        self.assertEqual(len(c.refusals), 2)

    def test_an_unreadable_ack_is_never_sent_so_no_later_refusal_is_mistaken_for_it(self):
        d, c = self.serve_daemon(answer=lambda f: [ok(f["id"], {"n": 3})])
        c.request_timeout = 2
        for bad in (float("nan"), "x", -1, 1.5, None, True, 2**53):
            with self.assertRaises(TypeError):
                c.ack("r", bad)
        for room in ("\ud800", None, 5, b"r"):
            with self.assertRaises(TypeError):
                c.ack(room, 1)
        self.assertEqual(outcome(lambda: c.request("x")), ("ok", {"n": 3}))
        self.assertEqual([json.loads(line)["type"] for line in d.received], ["request"])

    def test_a_line_of_exactly_the_limit_is_sent_and_one_byte_over_is_not(self):
        d, c = self.serve_daemon()
        overhead = len(kc.encode_line({"type": "ack", "room": "", "seq": 1}).encode())
        c.ack("r" * (kc.MAX_LINE_BYTES - overhead), 1)
        with self.assertRaises(TypeError):
            c.ack("r" * (kc.MAX_LINE_BYTES - overhead + 1), 1)
        c.ack("r", 2 ** 53 - 1)
        c.ack("r", 0)
        c.request_timeout = 2
        outcome(lambda: c.request("x"))
        self.assertEqual(len(d.received), 4)
        self.assertEqual(len(d.received[0]), kc.MAX_LINE_BYTES - 1)  # the line less its newline

    def test_a_valid_ack_is_sent_and_a_refusal_of_the_next_line_then_ends_that_request_at_once(self):
        d, c = self.serve_daemon(answer=lambda f: [{"type": "refusal", "rule": "protocol.decode", "reason": "unreadable"}])
        c.ack("r", 0)
        c.ack("r", 7)
        c.request_timeout = 5
        started = time.monotonic()
        kind, value = outcome(lambda: c.request("x"))
        self.assertLess(time.monotonic() - started, 3)
        self.assertEqual((kind, type(value)), ("raised", kc.ApiError))
        self.assertEqual(value.code, "protocol.decode")
        acks = [json.loads(line) for line in d.received if json.loads(line)["type"] == "ack"]
        self.assertEqual([(a["room"], a["seq"]) for a in acks], [("r", 0), ("r", 7)])

    def test_a_policy_refusal_still_comes_with_its_failed_response(self):
        def answer(f):
            fail = {"type": "response", "id": f["id"], "ok": False, "error": {"code": "refused", "message": "no"}}
            return [{"type": "refusal", "request": f["id"], "rule": "label", "reason": "too high"}, fail]

        c = self.serve(answer=answer)
        kind, value = outcome(lambda: c.request("x"))
        self.assertEqual((kind, type(value), value.code), ("raised", kc.ApiError, "refused"))
        self.assertEqual([r["rule"] for r in value.refusals], ["label"])


if __name__ == "__main__":
    unittest.main()
