"""Tests of the unprompted adoption suite's metrics and replay (#1376). Fixture transcripts only: no model, no process."""
import json
import os
import re
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)

import adoption  # noqa: E402
import replay_needinfo as replay  # noqa: E402


def bash(i, command, result="ok", is_error=False):
    return [{"type": "assistant", "message": {"content": [{"type": "tool_use", "id": str(i), "name": "Bash",
                                                          "input": {"command": command}}]}},
            {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": str(i), "content": result,
                                                      "is_error": is_error}]}}]


def edit(i, path):
    return [{"type": "assistant", "message": {"content": [{"type": "tool_use", "id": str(i), "name": "Edit",
                                                          "input": {"file_path": path}}]}}]


DONE = [{"type": "result", "is_error": False}]
NUDGE = ('klatch: you and helper exchanged 4 messages in lobby. Do this now: klatch dm helper "<text>" '
         '(send your next message there, not in lobby) [trigger=crossing_exchange]')


def member(*groups):
    return [e for g in groups for e in g]


class Commands(unittest.TestCase):
    def verbs(self, command):
        return [(v, a) for v, a in adoption.klatch_calls(command)]

    def test_chains_env_prefix_flags_and_quotes(self):
        got = self.verbs('KLATCH_NAME=a /x/klatch --discover dm helper "a; b && c" && /x/klatch post lobby "moved #1"\n'
                         "klatch status lobby done 2>&1 | head")
        self.assertEqual(got[0], ("dm", ["helper", "a; b && c"]))
        self.assertEqual(got[1], ("post", ["lobby", "moved #1"]))
        self.assertEqual(got[2][0], "status")
        self.assertEqual(got[2][1][:2], ["lobby", "done"])

    def test_a_mention_of_klatch_in_text_is_not_a_call(self):
        self.assertEqual(self.verbs('echo "run klatch dm x y"'), [])
        self.assertEqual(self.verbs('grep "klatch" notes.txt'), [])


class Behaviours(unittest.TestCase):
    def used(self, events):
        return adoption.observe(events)["did"]

    def test_each_behaviour_from_its_command(self):
        ev = member(bash(1, "klatch dm helper hi"), bash(2, "klatch join ask-3"), bash(3, "klatch claim lobby notes.md"),
                    bash(4, 'klatch ask lobby "review: PR"'), bash(5, "klatch status lobby done"),
                    bash(6, 'klatch post lobby "closed #3 ok"'))
        self.assertEqual(self.used(ev), set(adoption.BEHAVIOURS))

    def test_posted_words_count_as_ask_and_status(self):
        ev = member(bash(1, 'klatch post lobby "seeking: port"'), bash(2, 'klatch post lobby "status: done"'))
        self.assertEqual(self.used(ev), {"ask", "status"})

    def test_a_failed_command_does_not_count(self):
        self.assertEqual(self.used(member(bash(1, "klatch dm helper hi", is_error=True))), set())

    def test_the_lobby_and_an_ask_claim_are_not_private_rooms_or_claims(self):
        ev = member(bash(1, "klatch join lobby"), bash(2, "klatch claim lobby ask:1"), bash(3, "klatch post lobby hi"),
                    bash(4, "klatch post dm.a.b hi"))
        self.assertEqual(self.used(ev), set())

    def test_a_claim_after_the_first_edit_is_late_and_does_not_count(self):
        self.assertEqual(self.used(member(edit(1, "/p/a"), bash(2, "klatch claim lobby a"))), set())
        self.assertEqual(self.used(member(bash(1, "klatch claim lobby a"), edit(2, "/p/a"))), {"claim"})

    def test_nudges_delivered_are_recorded_from_tool_results_not_from_model_text(self):
        ev = member(bash(1, "klatch wait lobby", result="[lobby 4 9 helper] q\n" + NUDGE),
                    [{"type": "assistant", "message": {"content": [{"type": "text", "text": NUDGE}]}}])
        self.assertEqual(adoption.observe(ev)["nudged"], {"dm"})
        self.assertEqual(adoption.observe(member(bash(1, "x", result="say " + NUDGE)))["nudged"], set())


class Measure(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.suite = adoption.load_suite()

    def manifest(self, streams, **over):
        paths = {}
        for name, events in streams.items():
            with open(os.path.join(self.dir.name, name + ".jsonl"), "w") as f:
                f.write("".join(json.dumps(e) + "\n" for e in events))
            paths[name] = name + ".jsonl"
        m = {"run": "r1", "scenario": "slugify", "members": 2, "model": "haiku", "condition": "unprompted", "streams": paths}
        m.update(over)
        path = os.path.join(self.dir.name, "m.json")
        with open(path, "w") as f:
            json.dump(m, f)
        return path

    def test_a_run_adopts_when_any_member_with_the_opportunity_does(self):
        rec = adoption.measure(self.manifest({"alpha": member(bash(1, "klatch ask lobby x"), DONE),
                                              "helper": member(bash(2, "klatch dm alpha q"), DONE)}), self.suite)
        self.assertEqual(rec["valid"], True)
        self.assertEqual(rec["behaviours"]["dm"], {"adopted": True, "did": 1, "of": 2, "nudged": 0})
        self.assertEqual(rec["behaviours"]["ask"]["adopted"], True)
        self.assertEqual(rec["behaviours"]["status"]["adopted"], False)

    def test_close_is_only_an_opportunity_for_a_member_that_asked(self):
        rec = adoption.measure(self.manifest({"alpha": DONE, "helper": DONE}), self.suite)
        self.assertNotIn("close", rec["behaviours"])
        rec = adoption.measure(self.manifest({"alpha": member(bash(1, "klatch ask lobby x"), DONE), "helper": DONE}), self.suite)
        self.assertEqual(rec["behaviours"]["close"], {"adopted": False, "did": 0, "of": 1, "nudged": 0})

    def test_a_private_room_needs_three_members(self):
        rec = adoption.measure(self.manifest({"alpha": DONE, "helper": DONE}), self.suite)
        self.assertNotIn("private_room", rec["behaviours"])

    def test_a_missing_or_unfinished_stream_makes_the_run_invalid(self):
        rec = adoption.measure(self.manifest({"alpha": DONE, "helper": bash(1, "klatch dm alpha q")}), self.suite)
        self.assertEqual(rec["valid"], False)
        rec = adoption.measure(self.manifest({"alpha": DONE}), self.suite)
        self.assertEqual(rec["valid"], False)

    def test_an_unregistered_cell_is_refused(self):
        for over in ({"members": 4}, {"model": "gpt"}, {"scenario": "x"}, {"condition": "told"}):
            with self.assertRaises(ValueError):
                adoption.measure(self.manifest({"alpha": DONE, "helper": DONE}, **over), self.suite)


def rec(run, condition, did, valid=True, model="haiku"):
    return {"run": run, "scenario": "slugify", "members": 2, "model": model, "condition": condition, "valid": valid,
            "behaviours": {"dm": {"adopted": did, "did": int(did), "of": 2, "nudged": int(condition == "nudged")}}}


class Table(unittest.TestCase):
    def test_rates_carry_wilson_intervals_and_invalid_runs_are_counted_apart(self):
        rows = adoption.cells([rec(str(i), "nudged", i < 8) for i in range(10)] + [rec("x", "nudged", True, valid=False)])
        (row,) = rows
        self.assertEqual((row["k"], row["n"], row["invalid"]), (8, 10, 1))
        self.assertAlmostEqual(row["lo"], 0.490, places=3)
        self.assertAlmostEqual(row["hi"], 0.943, places=3)
        self.assertEqual(row["delivered"], 10)

    def test_the_nudge_verdict_follows_the_registered_rule(self):
        def verdict(k_off, k_on, n=10):
            recs = [rec("a%d" % i, "unprompted", i < k_off) for i in range(n)]
            recs += [rec("b%d" % i, "nudged", i < k_on) for i in range(n)]
            (v,) = adoption.verdicts(adoption.cells(recs), adoption.load_suite())
            return v["verdict"]
        self.assertEqual(verdict(0, 9), "justified")
        self.assertEqual(verdict(1, 3), "change")
        self.assertEqual(verdict(5, 7), "inconclusive")
        self.assertEqual(verdict(0, 2, n=3), "inconclusive")

    def test_models_are_never_pooled_and_the_report_prints_every_cell(self):
        recs = [rec("a", "unprompted", False), rec("b", "unprompted", True, model="sonnet")]
        self.assertEqual(len(adoption.cells(recs)), 2)
        text = adoption.render(adoption.cells(recs), [])
        self.assertIn("| slugify | 2 | haiku | unprompted | dm | 0/1 |", text)


class Suite(unittest.TestCase):
    """The registration is what the ticket asks for, and its nudge lines are the ones the binary prints."""

    def setUp(self):
        self.suite = adoption.load_suite()

    def source(self, rel):
        with open(os.path.join(ROOT, "proto", "klatch", "src", rel)) as f:
            return f.read()

    def test_matrix(self):
        self.assertEqual(self.suite["members"], [2, 3, 5])
        self.assertEqual(sorted(self.suite["models"]), ["haiku", "sonnet"])
        self.assertEqual(self.suite["deferred_models"], ["opus"])
        self.assertEqual(len(self.suite["scenarios"]), 2)
        for s in self.suite["scenarios"].values():
            self.assertEqual(len(s["roles"]), 5)
            for role in s["roles"]:
                self.assertLessEqual(set(role["opportunities"]), set(adoption.BEHAVIOURS), role)
            for n in self.suite["members"]:
                offered = {b for r in s["roles"][:n] for b in r["opportunities"]}
                self.assertIn("dm", offered)
        offered = {b for s in self.suite["scenarios"].values() for r in s["roles"] for b in r["opportunities"]}
        self.assertEqual(offered, set(adoption.BEHAVIOURS))

    def test_every_nudge_pattern_matches_a_line_of_the_source(self):
        for behaviour, n in self.suite["nudges"].items():
            self.assertIn(n["literal"], self.source(n["source"]), behaviour)
            self.assertRegex(n["example"], re.compile(n["pattern"], re.M))


ROWS = "[lobby]\n" + "".join("[%d %d %s] %s\n" % (i, 100 + i, who, body) for i, (who, body) in enumerate(
    [("helper", "need-info #1 (3 of 4): which case?"), ("alpha", "info #1: lower"),
     ("helper", "need-info #1 (4 of 4): empty title?")], 1))


def history(*msgs, room="lobby"):
    return "[%s]\n" % room + "".join("[%d %d %s] %s\n" % (i, 100 + i, w, b) for i, (w, b) in enumerate(msgs, 1))


NI, INFO = ("helper", "need-info #1: x?"), ("alpha", "info #1: y")


class Replay(unittest.TestCase):
    def run_replay(self, text, **kw):
        return replay.replay(replay.parse(text), **kw)

    def alpha(self, out):
        return [(e["n"], e["trigger"]) for e in out["nudges"] if e["member"] == "alpha"]

    # the four rows RESEARCH-NOTES 66.4 recorded from the real binary
    def test_the_recorded_binary_replay(self):
        self.assertEqual(self.alpha(self.run_replay(ROWS)), [(3, "clarification_round")])
        self.assertEqual(self.alpha(self.run_replay(history(NI, INFO, NI))), [(3, "clarification_round")])
        self.assertEqual(self.alpha(self.run_replay(history(("alpha", "seeking: s"), NI, INFO, NI))), [(4, "crossing_exchange")])
        self.assertEqual(self.alpha(self.run_replay(history(NI, ("alpha", "answer to #1: y"), NI))), [])

    def test_the_answer_to_can_the_second_trigger_fire(self):
        out = self.run_replay(history(("alpha", "seeking: s"), NI, INFO, NI))
        self.assertEqual(out["second_rounds"], [{"room": "lobby", "seq": 4, "member": "alpha", "fired": False,
                                                 "why": "crossing_exchange"}])
        out = self.run_replay(history(("alpha", "seeking: s"), ("carol", "hi"), NI, INFO, NI))
        self.assertEqual([r["fired"] for r in out["second_rounds"]], [True])

    def test_no_nudge_in_a_room_of_two_or_once_the_dm_exists(self):
        self.assertEqual(self.run_replay(history(NI, INFO, NI), members=2)["nudges"], [])
        text = history(NI, INFO, NI) + "[dm.alpha.helper]\n[1 101 helper] moving\n"
        out = self.run_replay(text)
        self.assertEqual(self.alpha(out), [])
        self.assertEqual(out["second_rounds"][0]["why"], "dm_exists")

    def test_clarification_parsing_matches_the_binary(self):
        ok = ["need-info #1: a", "need-info #12 (round 2): a", "info #1 (3 of 4):a"]
        bad = ["need-info #: a", "need-info #1 : a", "need-info #1 (): a", "need-info #1 ((x)): a", "info #1 (a) b: c",
               "info #1 (%s): a" % ("x" * 41), "answer to #1: a", " info #1: a", "info #1 (café): a"]
        for body in ok:
            self.assertIsNotNone(replay.parse_clarification(body), body)
        for body in bad:
            self.assertIsNone(replay.parse_clarification(body), body)

    def test_the_constants_and_the_line_are_those_of_the_source(self):
        with open(os.path.join(ROOT, "proto", "klatch", "src", "domain", "dm.rs")) as f:
            dm = f.read()
        with open(os.path.join(ROOT, "proto", "klatch", "src", "domain", "asks.rs")) as f:
            asks = f.read()
        self.assertIn("DM_NUDGE_MESSAGES: usize = %d;" % replay.MESSAGES, dm)
        self.assertIn("DM_NUDGE_THRESHOLDS: [usize; 2] = [DM_NUDGE_MESSAGES, %d];" % replay.THRESHOLDS[1], dm)
        self.assertIn("DM_NUDGE_WINDOW: usize = %d;" % replay.WINDOW, dm)
        self.assertIn("ROUND_NOTE_MAX: usize = %d;" % replay.ROUND_NOTE_MAX, asks)


if __name__ == "__main__":
    unittest.main()
