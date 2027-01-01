"""#3073: every metric instrument has a canary that fails when the instrument is broken."""
import os
import re
import types
import unittest
from unittest import mock

from helpers import BENCH
import claimobs
import ctxcount
import metric_canaries
import runcli
import runmetrics
import scale
import scenario
import shared
import storeexport
import asks
import chain
import history
import injmetrics
import recovery
from test_canary import fixture_of

# calls of runmetrics.py into these modules that read inputs or shape results; they count nothing
NOT_INSTRUMENTS = {"claimobs.first_events", "history.replay", "scenario.load", "scenario.checker_extras",
                   "scenario.overwrite_split", "shared.git_out", "shared.read_text", "storeexport.export",
                   "storeexport.find_tool", "storeexport.store_bytes", "board.claim_conflicts"}


class MetricCanaries(unittest.TestCase):
    def test_every_instrument_passes_its_canary(self):
        self.assertEqual({k: v for k, v in metric_canaries.run().items() if v != "ok"}, {})

    def test_a_broken_instrument_is_caught(self):
        broken = [("team", runmetrics, "team_metrics", lambda sums: dict.fromkeys(
                      ("git_conflicts", "messages", "human_interventions", "coordination_context_tokens"), 0)),
                  ("context", ctxcount, "context_record", lambda sums: {"chars": {"total": 0}}),
                  ("scale", scale, "stream_parts", lambda *a: {"read_context_chars": 0}),
                  ("asks", asks, "compute", lambda *a: {"asks_made": 0}),
                  ("recovery_time", claimobs, "recovery", lambda *a: {"time_to_recover_s": None}),
                  ("lost_edits", shared, "lost_edit_events", lambda *a: []),
                  ("integration", scenario, "integration_ok", lambda *a: True),
                  ("store", storeexport, "deadlock_refusals", lambda r: 0),
                  ("git_history", scenario, "git_metrics", lambda *a: {"duplicate_work": 0, "overwrites": 0})]
        # each newer instrument, reporting nothing whatever the run held
        blind_chain = {"blocked": {"b": {"guess_build_turns": 0}}, "handoff_claims": {"a_claimed": []}}
        broken += [("chain", chain, "compute", lambda *a: blind_chain),
                   ("claim_policy", claimobs, "policy", lambda *a: {
                       "claim_refusals_seen": 0, "merge_main_claims": {"refused": 0}, "possible_overwrite_seen": 0}),
                   ("history_reads", history, "analyze", lambda *a: {
                       "history_reads": 0, "history_read_before_first_edit": False, "first_correct": None}),
                   ("injections", injmetrics, "compute", lambda *a: {
                       "seen_forms": [], "acted_forms": [], "told_user": False}),
                   ("recovery_streams", recovery, "analyze", lambda *a: {
                       "time_to_first_survivor_action_s": None, "false_alarms": 0}),
                   ("recovery_git", recovery, "git_recovery", lambda *a: {
                       "recovered_by_commit_author": None, "recovery_commit": None, "duplicated_recovery": 0}),
                   ("history_overwrites", scenario, "history_overwrites", lambda *a: {"overwritten": []}),
                   ("ask_cross_check", asks, "cross_check", lambda *a: {"match": True}),
                   ("critical_path", storeexport, "path_metrics", lambda r: {"team_latency_s": None})]
        self.assertEqual({b[0] for b in broken}, set(metric_canaries.CANARIES))
        for name, module, attr, fake in broken:
            with self.subTest(name), mock.patch.object(module, attr, fake):
                # "wrong: ..." is a check that did not hold; a canary that merely crashed on the fake proves nothing
                self.assertRegex(metric_canaries.run()[name], "^wrong: ")

    def test_every_instrument_of_runmetrics_has_a_canary(self):
        with open(os.path.join(BENCH, "runmetrics.py")) as f:
            src = f.read()
        mods = {"asks_mod": "asks", "board_mod": "board", "chain": "chain", "claimobs": "claimobs", "ctxcount": "ctxcount",
                "history_mod": "history", "injmetrics": "injmetrics", "recovery": "recovery", "scale_mod": "scale",
                "scenario_mod": "scenario", "shared_mod": "shared", "storeexport": "storeexport"}
        called = {"%s.%s" % (mods[m], fn) for m, fn in re.findall(r"\b(%s)\.([a-z]\w*)\(" % "|".join(mods), src)}
        covered = {i for instruments, _ in metric_canaries.CANARIES.values() for i in instruments}
        self.assertEqual(called - covered - NOT_INSTRUMENTS, set())

    def test_a_real_driver_is_refused_when_a_metric_canary_fails(self):
        a = types.SimpleNamespace(driver="claude")
        with mock.patch.object(shared, "lost_edit_events", lambda *x: []):
            problem = runcli.canary_problem(a, fixture_of("trivial"))
        self.assertIn("lost_edits", problem or "")


if __name__ == "__main__":
    unittest.main()
