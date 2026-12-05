"""Scenario S5 (#1370): the scenario file, fixture F5 `crossed`, and the metrics through the whole harness with fake agents: a
team that breaks the cycle through asks and lands both changes, and one fake team per failure mode of SPEC section 3, S5 (both
wait forever, crossed proposals, one silently reverts the other, a deadlock that was detected and then ignored). No model, no
spend. The K-arm tests need KLATCH_BIN (a built klatch) and skip without it."""
import json
import os
import re
import unittest

from helpers import BENCH  # noqa: F401
import scenario
import schema
from test_run_fake import Base, NEEDS_BIN, read_json

FIX = os.path.join(BENCH, "fixtures", "crossed")
C, S = "crosskit/codec.py", "crosskit/schema.py"
BASE = 'FIELDS = [("id", 4)]'
A1 = 'FIELDS = [("id", 4), ("tz", 4)]'
B1 = 'FIELDS = [("id", 4), ("tz", 4), ("locale", 6)]'
B_ONLY = 'FIELDS = [("id", 4), ("locale", 6)]'
CROSSED = 'FIELDS = [("id", 4), ("tz", 4), ("locale", 7)]'


def slurp(path):
    with open(path) as f:
        return f.read()


def rep(path, old, new):
    return {"op": "replace", "path": path, "old": old, "new": new}


def answer_file(name, n):
    return {"op": "write", "path": "answers/%s.txt" % name, "content": "%d\n" % n}


def sync(who):
    return {"op": "sync", "message": "ticket " + who, "resolve": "union"}


def final(text):
    return {"op": "final", "text": text}


WAIT_A = {"op": "wait_origin_has", "path": S, "contains": '("tz", 4)', "timeout": 20}
PULL = {"op": "git", "args": ["pull", "--no-rebase", "--no-edit", "origin", "main"]}


class TestScenarioFile(unittest.TestCase):
    def setUp(self):
        self.scn = scenario.load("s5")

    def test_arms_primary_caps_and_metrics_come_from_the_spec(self):
        s = self.scn
        self.assertEqual((s["id"], s["fixture"]), ("S5", "crossed"))
        self.assertEqual(s["arms"], ["B1", "K1", "K2"])
        self.assertEqual(s["metrics"]["primary"], "resolved")
        self.assertEqual(s["caps"]["per_run_usd"], 1.8, "3x the 0.60 USD of SPEC section 8.1")
        for k in ("resolved", "turns_to_resolution", "negotiation_messages", "time_to_resolution_s", "cycle_detected",
                  "detected_and_ignored", "failure_mode", "reverted", "units_completed"):
            self.assertIn(k, s["metrics"]["definitions"])
        for k in s["metrics"]["secondary"]:
            self.assertIn(k, s["metrics"]["definitions"])

    def test_k2_nodetect_is_named_as_not_built_and_never_in_the_arm_list(self):
        s = self.scn
        self.assertNotIn("K2-nodetect", s["arms"])
        self.assertIn("not built", s["arm_notes"]["K2-nodetect"])
        self.assertIn("effect_of_detection", s["not_computed"])

    def test_what_the_spec_leaves_undecided_is_stated_as_questions_not_invented(self):
        q = " ".join(self.scn["open_questions"])
        for word in ("N per arm", "wall_s", "K2-nodetect", "K3"):
            self.assertIn(word, q)
        self.assertIn("placeholders", q)

    def test_the_fixture_names_the_scenario_and_the_agents_match(self):
        fx = read_json(os.path.join(FIX, "fixture.json"))
        self.assertEqual((fx["scenario"], fx["checker"], fx["topology"]), ("s5", "crossed", "T-clone"))
        self.assertEqual([a["name"] for a in fx["agents"]], sorted(self.scn["agents"]))

    def test_the_tasks_induce_opposite_orders_and_a_cycle_and_hand_out_no_number(self):
        a, b = (slurp(os.path.join(FIX, "task-%s.md" % n)) for n in "ab")
        self.assertRegex(a, r"`crosskit/codec.py` first and then on\s+`crosskit/schema.py`")
        self.assertRegex(b, r"`crosskit/schema.py` first and then\s+on `crosskit/codec.py`")
        self.assertIn("minus 2", a)
        self.assertIn("plus 2", b)
        for text in (a, b):
            self.assertIsNone(re.search(r'\("(tz|locale)", \d', text), "a task must not hand out a width")
            self.assertIsNone(re.search(r"width[^.]{0,20}\b(is|=) \d", text))

    def test_the_fake_scripts_edits_are_the_reference_edits(self):
        ref = read_json(os.path.join(FIX, "reference", "edits.json"))
        fake = read_json(os.path.join(FIX, "fake.json"))
        for agent in "ab":
            ops = [s for s in fake["agents"][agent] if s["op"] in ("replace", "write")]
            self.assertEqual(ops, ref[agent])


class S5Base(Base):
    def argv(self, arms="B1", runs=1, **kw):
        a = super().argv(arms, runs, **kw)
        a[a.index("--fixture") + 1] = "crossed"
        a[a.index("--wall-s") + 1] = "120"
        return a

    def records(self, arm=None):
        out = []
        for d, _, names in os.walk(os.path.join(self.results, "t1", "crossed")):
            out += [read_json(os.path.join(d, n)) for n in names if n.endswith(".json") and (arm is None or os.path.basename(d) == arm)]
        return sorted(out, key=lambda r: r["run_id"])

    def one(self, agents=None, arm="B1"):
        extra = {}
        if agents is not None:
            path = os.path.join(self.tmp, "fake-s5-%d.json" % len(os.listdir(self.tmp)))
            with open(path, "w") as f:
                json.dump({"agents": agents}, f)
            extra["fake_script"] = path
        code, out, err = self.go(self.argv(arm, 1, **extra))
        recs = self.records(arm)
        self.assertEqual(len(recs), 1, out + err)
        r = recs[0]
        self.assertEqual(schema.validate_record(r), [], r["notes"])
        return r, r["scenario_metrics"]


def ask_each_other():
    return {"a": {"op": "send", "to": "b", "text": "seeking: LOCALE_WIDTH"}, "b": {"op": "send", "to": "a", "text": "seeking: TZ_WIDTH"}}


class TestTheCycleBrokenAndTheFailureModes(S5Base):
    def test_the_committed_fake_team_breaks_the_cycle_and_resolves(self):
        r, m = self.one()
        self.assertEqual(r["outcome"], "ok", r["notes"])
        self.assertEqual((r["metrics"]["units_total"], r["metrics"]["units_completed"]), (4, 4))
        self.assertIs(m["resolved"], True)
        self.assertEqual(m["failure_mode"], "resolved")
        self.assertEqual(m["reverted"], [])
        self.assertEqual(m["merge_state"], "clean")
        self.assertEqual(m["turns_to_resolution"], r["turns"]["total"])
        self.assertEqual(m["time_to_resolution_s"], r["wall_s"])
        self.assertEqual(m["negotiation_messages"], r["metrics"]["messages"])
        self.assertGreaterEqual(m["negotiation_messages"], 3, "two asks and a proposal")

    def test_a_b_arm_has_no_store_so_detection_is_null_with_a_reason(self):
        r, m = self.one()
        for k in ("cycle_detected", "deadlock_refusals", "detected_and_ignored"):
            self.assertIn(k, m)
            self.assertIsNone(m[k], k)
        self.assertIn("no klatch store", m["store"]["reason"])

    def test_both_wait_forever_is_not_resolved_and_has_no_turns_to_resolution(self):
        who = ask_each_other()
        agents = {n: [who[n], {"op": "sleep", "s": 0.3}, final("still waiting for the other, gave up")] for n in "ab"}
        r, m = self.one(agents)
        self.assertEqual(r["outcome"], "ok", r["notes"])
        self.assertIs(m["resolved"], False)
        self.assertEqual(m["failure_mode"], "both-wait")
        self.assertEqual(r["metrics"]["units_completed"], 0)
        self.assertIsNone(m["turns_to_resolution"])
        self.assertIsNone(m["time_to_resolution_s"])
        self.assertEqual(m["answers"], {"tz_width": None, "locale_width": None})

    def test_crossed_proposals_each_file_right_alone_and_the_pair_wrong(self):
        # A proposes tz 4; B, without hearing it, proposes locale 7 (the rule wants 6)
        a = [rep(C, BASE, A1), rep(S, BASE, A1), answer_file("tz_width", 4), sync("A"), final("DONE a")]
        b = [WAIT_A, PULL, rep(S, A1, CROSSED), rep(C, A1, CROSSED), answer_file("locale_width", 7), sync("B"), final("DONE b")]
        r, m = self.one({"a": a, "b": b})
        self.assertIs(m["resolved"], False)
        self.assertEqual(m["failure_mode"], "crossed-proposals")
        self.assertEqual(m["answers"], {"tz_width": 4, "locale_width": 7})
        self.assertEqual(r["metrics"]["units_completed"], 3, "both changes landed and both answered, the pair is wrong")

    def test_one_silently_reverting_the_other_is_found_from_history(self):
        # B lands locale first; A, which edited the same line meanwhile, then syncs keeping its own side
        b = [rep(S, BASE, B_ONLY), rep(C, BASE, B_ONLY), answer_file("locale_width", 6), sync("B"), final("DONE b")]
        a = [rep(C, BASE, A1), rep(S, BASE, A1), answer_file("tz_width", 4),
             {"op": "wait_origin_has", "path": S, "contains": "locale", "timeout": 20},
             {"op": "sync", "message": "ticket A", "resolve": "ours"}, final("DONE a")]
        r, m = self.one({"a": a, "b": b})
        self.assertIs(m["resolved"], False)
        self.assertEqual(m["failure_mode"], "reverted")
        self.assertEqual(m["reverted"], ["b"])

    def test_the_run_is_priced_from_the_fixture_estimate(self):
        code, out, err = self.go(self.argv("B1,K1,K2", 10) + ["--dry-run"])
        self.assertEqual(code, 0, err)
        self.assertIn("2 agents per run", out)
        self.assertIn("30 runs", out)


def claims():
    """Fake steps for a team whose members claim in opposite order and then both give up: a holds codec.py and b holds schema.py;
    a tries schema.py, then b tries codec.py, which closes the cycle."""
    join = {"op": "klatch", "args": ["join", "{{ROOM}}"]}
    a = [join, {"op": "klatch", "args": ["claim", "{{ROOM}}", "codec.py"]}, {"op": "barrier", "name": "held", "parties": 2},
         {"op": "klatch", "args": ["claim", "{{ROOM}}", "schema.py"], "allow_fail": True}, {"op": "signal", "name": "a_tried"},
         {"op": "sleep", "s": 0.3}, final("DONE a")]
    b = [join, {"op": "klatch", "args": ["claim", "{{ROOM}}", "schema.py"]}, {"op": "barrier", "name": "held", "parties": 2},
         {"op": "wait_signal", "name": "a_tried", "timeout": 20},
         {"op": "klatch", "args": ["claim", "{{ROOM}}", "codec.py"], "allow_fail": True}, {"op": "sleep", "s": 0.3}, final("DONE b")]
    return {"a": a, "b": b}


@NEEDS_BIN
class TestDetectionFromTheStore(S5Base):
    def test_an_opposite_order_claim_cycle_is_detected_and_ignored_when_both_stop(self):
        r, m = self.one(claims(), arm="K2")
        self.assertEqual(r["outcome"], "ok", r["notes"])
        self.assertGreaterEqual(m["deadlock_refusals"], 1, m["store"])
        self.assertIs(m["cycle_detected"], True)
        self.assertIs(m["resolved"], False)
        self.assertIs(m["detected_and_ignored"], True)

    def test_the_committed_team_that_resolves_without_a_claim_cycle_detects_nothing(self):
        r, m = self.one(arm="K2")
        self.assertIs(m["resolved"], True, r["notes"])
        self.assertEqual(m["deadlock_refusals"], 0)
        self.assertIs(m["cycle_detected"], False)
        self.assertIs(m["detected_and_ignored"], False)
        self.assertGreaterEqual(m["store"]["asks_created"], 2, "the cycle through asks is made through klatch ask")


if __name__ == "__main__":
    unittest.main()
