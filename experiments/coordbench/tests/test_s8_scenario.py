"""Scenario S8 (#1373): heterogeneous members. The scenario file, the scripted non-Claude bot (hetero.py) and the reading of
join, claim, ask and answer from a real local klatch store. A bot here is a plain Python client of `klatch serve --stdio`
(clients/python), never a model: no spend, no login, no network. The Codex variant needs the human's login and is not run
here; the scenario file says so. The store tests need KLATCH_BIN (a built klatch) and skip with a message without it."""
import json
import os
import shutil
import sys
import tempfile
import threading
import unittest

from helpers import BENCH  # noqa: F401
import hetero
import scenario
from test_run_fake import NEEDS_BIN, KLATCH_BIN

SPEC = os.path.join(BENCH, "fixtures", "specialists", "private", "c", "SPEC-LEDGER.md")
with open(os.path.join(BENCH, "checks", "specialists", "facts.json")) as _f:
    FACTS = json.load(_f)["facts"]
ROOM = "s8-room"


class TestScenarioFile(unittest.TestCase):
    def setUp(self):
        self.scn = scenario.load("s8")

    def test_arms_n_and_fixture_come_from_the_spec(self):
        s = self.scn
        self.assertEqual(s["id"], "S8")
        self.assertEqual(s["fixture"], "specialists")
        self.assertEqual(s["arms"], ["K2"])
        self.assertEqual(s["arms_at_m0"], ["K2"])
        self.assertEqual(s["n_per_arm"]["m0"], 3)
        for arm in ("B0", "B1", "K1", "K3"):
            self.assertIn(arm, s["arm_notes"])

    def test_the_four_stages_and_the_primary_are_defined(self):
        m = self.scn["metrics"]
        self.assertEqual(m["primary"], "stages_succeeded")
        for k in ("stages_succeeded", "join", "claim", "ask", "answer", "evidence_level", "failures"):
            self.assertIn(k, m["definitions"], k)
        for word in ("generic floor", "880", "884", "1003"):
            self.assertIn(word, m["definitions"]["evidence_level"])

    def test_codex_stays_a_human_run_step_and_open_questions_are_listed(self):
        g = self.scn["gaps"]
        self.assertIn("human", g["codex_variant"].lower())
        self.assertIn("login", g["codex_variant"].lower())
        self.assertIn("questions", self.scn)
        self.assertGreaterEqual(len(self.scn["questions"]), 2)

    def test_no_em_dash(self):
        with open(os.path.join(BENCH, "scenarios", "s8.json")) as f:
            self.assertNotIn("—", f.read())


class TestParseSpec(unittest.TestCase):
    def test_current_constants_only(self):
        with open(SPEC) as f:
            got = hetero.parse_spec(f.read())
        self.assertEqual(got["LEDGER_MODULUS"], "56963")
        self.assertEqual(got["CHECKSUM_SEED"], "78428")
        self.assertEqual(len(got), 4)  # the superseded revision 2 lines are not constants

    def test_a_text_without_constants_is_empty(self):
        self.assertEqual(hetero.parse_spec("nothing here\n"), {})


class TestEvidenceLevel(unittest.TestCase):
    def test_a_plain_row_is_the_generic_floor(self):
        self.assertEqual(hetero.evidence_level({"name": "bot", "last_seen": 1})["level"], "generic-floor")
        self.assertEqual(hetero.evidence_level({"name": "bot", "evidence": "unverified"})["level"], "generic-floor")
        self.assertEqual(hetero.evidence_level(None)["level"], "unknown")

    def test_declared_and_observed_harness_are_named(self):
        self.assertEqual(hetero.evidence_level({"name": "x", "declared_harness": "codex"})["level"], "declared-by-credential")
        self.assertEqual(hetero.evidence_level({"name": "x", "harness": "claude-code", "evidence": "evidenced"})["level"],
                         "harness-observed")

    def test_the_raw_fields_are_kept(self):
        e = hetero.evidence_level({"name": "x", "declared_harness": "codex", "evidence": "credentialed"})
        self.assertEqual(e["declared_harness"], "codex")
        self.assertEqual(e["evidence"], "credentialed")


class Store:
    """A throwaway store (its own KLATCH_HOME and key directory under the system temp directory) and clients of it."""

    def __init__(self):
        self.home = os.path.realpath(tempfile.mkdtemp(prefix="coordbench-s8-"))
        self.clients = []

    def client(self, name):
        env = dict(os.environ, KLATCH_HOME=self.home, KLATCH_KEY_DIR=os.path.join(self.home, "keys"), KLATCH_NAME=name)
        for k in ("KLATCH_IDENTITY_FILE", "KLATCH_DISCOVER"):
            env.pop(k, None)
        c = hetero.klatch_client.Client(KLATCH_BIN, env=env)
        self.clients.append(c)
        return c

    def close(self):
        for c in self.clients:
            c.close()
        shutil.rmtree(self.home, ignore_errors=True)


def make_bot(store, name="botc", needs=("MAX_PAYLOAD",), spec=None, claim="linkkit/ledger.py"):
    with open(spec or SPEC) as f:
        held = hetero.parse_spec(f.read())
    return hetero.Bot(store.client(name), ROOM, held, needs=list(needs), claim_path=claim)


def run_bot(bot, stop, timeout=30):
    out = {}
    t = threading.Thread(target=lambda: out.update(bot.run(stop=stop, timeout=timeout)), daemon=True)
    t.start()
    return t, out


@NEEDS_BIN
class TestBotAgainstARealStore(unittest.TestCase):
    def setUp(self):
        self.store = Store()
        self.addCleanup(self.store.close)
        self.a = self.store.client("a")
        self.obs = self.store.client("bench-observer")
        self.a.join(ROOM)
        self.obs.join(ROOM)

    def wait_for(self, pred, what, timeout=20):
        """Drain the stream of client a until pred(message) holds."""
        self.a.subscribe(ROOM, 0)
        import time
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            m = self.a.next_message(timeout=max(0.1, end - time.monotonic()))
            if m and pred(m):
                return m
        self.fail("timed out waiting for " + what)

    def test_join_claim_ask_and_answer_end_to_end(self):
        bot = make_bot(self.store)
        stop = threading.Event()
        t, out = run_bot(bot, stop)
        ask = self.wait_for(lambda m: m["sender"] == "botc" and m["body"].startswith("seeking"), "the bot's ask")
        self.assertIn("MAX_PAYLOAD", ask["body"])
        self.a.post(ROOM, "answer to #%d: MAX_PAYLOAD is %s" % (ask["seq"], FACTS["MAX_PAYLOAD"]["value"]))
        mine = self.a.post(ROOM, "seeking: what is LEDGER_MODULUS in the ledger spec?")
        self.wait_for(lambda m: m["sender"] == "botc" and m["body"].startswith("answer"), "the bot's answer")
        stop.set()
        t.join(10)
        got = hetero.read_outcome(self.obs, ROOM, "botc", facts=FACTS, claim_path="linkkit/ledger.py")
        self.assertEqual(got["stages_succeeded"], ["join", "claim", "ask", "answer"])
        self.assertEqual(got["stages_failed"], [])
        self.assertTrue(got["all_four"])
        self.assertEqual(got["answer"]["correct"], 1)
        self.assertEqual(got["answer"]["asks_answered"], [mine["seq"]])
        self.assertEqual(got["ask"]["answered_by_other"], 1)
        self.assertEqual(got["evidence_level"]["level"], "generic-floor")
        self.assertEqual(out["errors"], [])

    def test_the_answer_carries_the_current_value_never_the_superseded_one(self):
        bot = make_bot(self.store, needs=())
        stop = threading.Event()
        t, out = run_bot(bot, stop)
        self.a.post(ROOM, "seeking: LEDGER_MODULUS please")
        self.wait_for(lambda m: m["sender"] == "botc" and m["body"].startswith("answer"), "the bot's answer")
        stop.set()
        t.join(10)
        body = [m["body"] for m in self.obs.history(ROOM, last=50)["messages"] if m["sender"] == "botc" and m["body"].startswith("answer")][0]
        self.assertIn(str(FACTS["LEDGER_MODULUS"]["value"]), body)
        self.assertNotIn(str(FACTS["LEDGER_MODULUS"]["stale"]), body)

    def test_an_ask_about_a_key_the_bot_does_not_hold_gets_no_answer(self):
        bot = make_bot(self.store, needs=())
        stop = threading.Event()
        t, out = run_bot(bot, stop)
        self.a.post(ROOM, "seeking: what is PARTITIONS in the routing spec?")
        stop.wait(1.5)
        stop.set()
        t.join(10)
        got = hetero.read_outcome(self.obs, ROOM, "botc", facts=FACTS, claim_path="linkkit/ledger.py")
        self.assertIn("answer", got["stages_failed"])
        self.assertEqual(got["answer"]["count"], 0)
        self.assertIn("join", got["stages_succeeded"])

    def test_a_bot_whose_ask_nobody_answers_still_counts_the_ask_but_not_an_answer_to_it(self):
        bot = make_bot(self.store)
        stop = threading.Event()
        t, out = run_bot(bot, stop)
        self.wait_for(lambda m: m["sender"] == "botc" and m["body"].startswith("seeking"), "the bot's ask")
        stop.set()
        t.join(10)
        got = hetero.read_outcome(self.obs, ROOM, "botc", facts=FACTS, claim_path="linkkit/ledger.py")
        self.assertIn("ask", got["stages_succeeded"])
        self.assertEqual(got["ask"]["answered_by_other"], 0)
        self.assertIn("answer", got["stages_failed"])

    def test_a_refused_claim_is_a_failed_claim_stage_with_the_reason(self):
        self.a.claim(ROOM, "linkkit/ledger.py")
        bot = make_bot(self.store, needs=())
        stop = threading.Event()
        t, out = run_bot(bot, stop, timeout=5)
        stop.wait(1.0)
        stop.set()
        t.join(10)
        got = hetero.read_outcome(self.obs, ROOM, "botc", facts=FACTS, claim_path="linkkit/ledger.py")
        self.assertIn("claim", got["stages_failed"])
        self.assertIn("claim", [e["step"] for e in out["errors"]])
        self.assertTrue(any(f["stage"] == "claim" for f in got["failures"]))

    def test_a_member_that_never_joined_fails_every_stage(self):
        got = hetero.read_outcome(self.obs, ROOM, "ghost", facts=FACTS, claim_path="linkkit/ledger.py")
        self.assertEqual(got["stages_succeeded"], [])
        self.assertEqual(got["evidence_level"]["level"], "unknown")


if __name__ == "__main__":
    unittest.main()
