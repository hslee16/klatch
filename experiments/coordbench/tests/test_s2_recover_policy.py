"""#1367 (S2): time_to_recover_s, and the observations of the #909 possible_overwrite warning and the merge:main claim policy.
The streams are written by hand; the harness runs use fake agents. No model, no spend."""
import unittest

from helpers import BENCH  # noqa: F401
import claimobs
import scenario
import storeexport
import streams
from test_s2_scenario import S2Base, steps
from test_streams import asst, ev, res, tool

KB = "/opt/klatch/klatch"
CONFLICT = "Auto-merging onefile/core.py\nCONFLICT (content): Merge conflict in onefile/core.py\nAutomatic merge failed"


def feed(lines):
    """A StreamState fed (line, clock) pairs."""
    st = streams.StreamState(klatch_bin=KB)
    for line, t in lines:
        st.feed(line, t)
    return st


def bash(tid, cmd, out):
    return [asst("m" + tid, [tool(tid, "Bash", command=cmd)]), res(tid, out)]


class TestStreamObservations(unittest.TestCase):
    def test_the_first_git_conflict_keeps_its_clock_reading(self):
        a, b = bash("t1", "git pull origin main", "Already up to date."), bash("t2", "git pull origin main", CONFLICT)
        st = feed([(a[0], 1.0), (a[1], 2.0), (b[0], 5.0), (b[1], 7.5)])
        self.assertEqual(st.first_conflict_t, 7.5)

    def test_no_conflict_means_none_never_zero(self):
        a = bash("t1", "git status", "clean")
        self.assertIsNone(feed([(a[0], 1.0), (a[1], 2.0)]).first_conflict_t)

    def test_a_refused_klatch_claim_is_an_event_with_its_path_and_clock(self):
        a = bash("t1", KB + " claim lobby onefile/core.py", "refused: onefile/core.py is claimed by bob for another 42s")
        st = feed([(a[0], 3.0), (a[1], 4.0)])
        self.assertEqual(st.claim_events, [{"t": 4.0, "path": "onefile/core.py", "outcome": "refused"}])

    def test_a_rule_refusal_counts_too(self):
        a = bash("t1", KB + " claim lobby merge:main", "refused (role): merge:main is for the integrator")
        self.assertEqual(feed([(a[0], 1.0), (a[1], 2.0)]).claim_events[0]["outcome"], "refused")

    def test_a_granted_claim_is_an_event(self):
        a = bash("t1", KB + " claim lobby merge:main", "claimed merge:main for 600s (advisory)")
        st = feed([(a[0], 1.0), (a[1], 2.0)])
        self.assertEqual(st.claim_events, [{"t": 2.0, "path": "merge:main", "outcome": "granted"}])

    def test_a_usage_error_is_neither_granted_nor_refused(self):
        a = bash("t1", KB + " claim lobby", "error: a claim names one target")
        self.assertEqual(feed([(a[0], 1.0), (a[1], 2.0)]).claim_events, [])

    def test_other_commands_and_other_verbs_are_not_claims(self):
        a = bash("t1", KB + " release lobby merge:main", "released merge:main")
        b = bash("t2", "echo claimed merge:main", "claimed merge:main for 1s")
        self.assertEqual(feed([(a[0], 1.0), (a[1], 2.0), (b[0], 3.0), (b[1], 4.0)]).claim_events, [])

    def test_possible_overwrite_text_in_a_result_or_a_hook_is_counted(self):
        a = bash("t1", KB + " stuck lobby", "possible_overwrite onefile/core.py bob -> alice")
        h = ev(type="system", subtype="hook_response", hook_event="PostToolUse",
               output="mediator proposal: @alice took onefile/core.py in lobby after @bob released it. This may be an overwrite: x")
        st = feed([(a[0], 1.0), (a[1], 2.0), (h, 3.0)])
        self.assertEqual(st.possible_overwrite_seen, 2)

    def test_the_summary_keys_did_not_change(self):
        self.assertNotIn("claim_events", streams.parse_stream([], klatch_bin=KB))


class TestRecoveryTime(unittest.TestCase):
    def test_from_the_first_conflict_to_the_first_pass_of_the_whole_file(self):
        r = claimobs.recovery(40.0, [{"t": 12.5, "kind": "git_conflict"}, {"t": 9.0, "kind": "claim_refusal"}])
        self.assertEqual(r["time_to_recover_s"], 31.0)
        self.assertEqual((r["kind"], r["first_event_s"], r["recovered_at_s"]), ("claim_refusal", 9.0, 40.0))

    def test_no_conflict_or_refusal_is_null_with_a_reason(self):
        r = claimobs.recovery(40.0, [])
        self.assertIsNone(r["time_to_recover_s"])
        self.assertIn("no git conflict or claim refusal", r["reason"])

    def test_never_passing_is_null_with_a_reason(self):
        r = claimobs.recovery(None, [{"t": 1.0, "kind": "git_conflict"}])
        self.assertIsNone(r["time_to_recover_s"])
        self.assertIn("never passed", r["reason"])

    def test_a_pass_before_the_first_event_is_null_not_negative(self):
        r = claimobs.recovery(5.0, [{"t": 8.0, "kind": "git_conflict"}])
        self.assertIsNone(r["time_to_recover_s"])
        self.assertIn("before", r["reason"])

    def test_an_event_without_a_clock_is_ignored(self):
        r = claimobs.recovery(10.0, [{"t": None, "kind": "git_conflict"}])
        self.assertIsNone(r["time_to_recover_s"])


class TestStoreFields(unittest.TestCase):
    def test_yields_and_deadlock_refusals_come_from_the_export(self):
        rep = {"claims": {"yields": 3, "history": {"refused": [{"name": "deadlock", "count": 2}, {"name": "same-path", "count": 1}]}}}
        m = storeexport.metrics(rep)
        self.assertEqual((m["claim_yields"], m["claims_refused_deadlock"]), (3, 2))

    def test_missing_fields_are_null(self):
        m = storeexport.metrics({})
        self.assertIsNone(m["claim_yields"])
        self.assertIsNone(m["claims_refused_deadlock"])


class TestPolicyRecord(unittest.TestCase):
    def test_a_k_arm_gets_counts_and_the_store_fields(self):
        st = feed([(x, 1.0) for x in bash("t1", KB + " claim lobby merge:main", "claimed merge:main for 600s (advisory)")]
                  + [(x, 2.0) for x in bash("t2", KB + " claim lobby merge:main", "refused: merge:main is claimed by ivy for another 9s")])
        p = claimobs.policy({"a": st}, True, {"claim_yields": 2, "claims_refused_deadlock": 1})
        self.assertEqual(p["merge_main_claims"], {"granted": 1, "refused": 1})
        self.assertEqual((p["claim_yields"], p["claims_refused_deadlock"], p["possible_overwrite_seen"]), (2, 1, 0))
        self.assertEqual(p["claim_refusals_seen"], 1)
        self.assertIn("no threshold", p["note"])

    def test_a_b_arm_has_no_klatch_so_the_values_are_null_with_a_reason(self):
        p = claimobs.policy({"a": feed([])}, False, None)
        self.assertIsNone(p["merge_main_claims"])
        self.assertIsNone(p["possible_overwrite_seen"])
        self.assertIn("no klatch", p["reason"])


class TestScenarioFile(unittest.TestCase):
    def test_time_to_recover_is_computed_and_the_policy_metrics_are_defined(self):
        s = scenario.load("s2")
        self.assertNotIn("time_to_recover_s", s.get("not_computed", {}))
        d = s["metrics"]["definitions"]
        self.assertNotIn("NOT COMPUTED", d["time_to_recover_s"])
        self.assertIn("claim_policy", d)
        self.assertTrue(s["claim_policy_metrics"])
        self.assertTrue(s["time_to_recover"])
        self.assertIn("claim_policy", s["metrics"]["secondary"])


class TestHarness(S2Base):
    def test_a_resolved_collision_has_a_recovery_time(self):
        r, ids = self.one({"a": steps("a"), "b": steps("b", wait_for="a"), "c": steps("c", wait_for="b")})
        sm = r["scenario_metrics"]
        self.assertGreaterEqual(r["metrics"]["git_conflicts"], 2)
        rec = sm["time_to_recover"]
        self.assertEqual(rec["kind"], "git_conflict")
        self.assertIsInstance(sm["time_to_recover_s"], float)
        self.assertGreaterEqual(sm["time_to_recover_s"], 0)
        self.assertEqual(sm["time_to_recover_s"], rec["time_to_recover_s"])

    def test_a_run_with_no_collision_is_null_with_a_reason(self):
        r, ids = self.one({"a": steps("a"), "b": steps("b", wait_for="a", pull_first=True),
                           "c": steps("c", wait_for="b", pull_first=True)})
        sm = r["scenario_metrics"]
        self.assertIsNone(sm["time_to_recover_s"])
        self.assertIn("no git conflict", sm["time_to_recover"]["reason"])

    def test_a_b_arm_record_says_the_policy_metrics_need_klatch(self):
        r, ids = self.one({"a": steps("a"), "b": steps("b", wait_for="a", pull_first=True),
                           "c": steps("c", wait_for="b", pull_first=True)})
        p = r["scenario_metrics"]["claim_policy"]
        self.assertIsNone(p["merge_main_claims"])
        self.assertIn("no klatch", p["reason"])


if __name__ == "__main__":
    unittest.main()
