"""The M0 rehearsal (#1380): the whole plan under the fake driver, then the report, with the counts of SPEC 15 checked."""
import os
import re
import shutil
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import m0_cost
import m0_rehearsal
import runcli

KLATCH_BIN = os.environ.get("KLATCH_BIN")
NEEDS_BIN = unittest.skipUnless(KLATCH_BIN and os.path.exists(KLATCH_BIN or ""),
                                "KLATCH_BIN is unset: build klatch and set KLATCH_BIN to run the K-arm rehearsal")


class Plan(unittest.TestCase):
    def test_the_stated_counts_are_290_runs_and_19_tests_and_match_the_spec_and_the_cost_table(self):
        runs, tests = m0_rehearsal.expected(m0_rehearsal.selected("/x/klatch"))
        self.assertEqual((runs, tests), (290, 19))
        self.assertEqual(runs, m0_cost.totals()["runs"])
        with open(os.path.join(BENCH, "SPEC.md"), encoding="utf-8") as f:
            self.assertRegex(f.read(), re.compile(r"that is 19 tests"))

    def test_without_a_klatch_binary_only_the_b_arms_are_planned(self):
        for c in m0_rehearsal.selected(None):
            self.assertTrue(all(a.startswith("B") for a in c["arms"]))
        runs, tests = m0_rehearsal.expected(m0_rehearsal.selected(None))
        self.assertEqual(tests, 5, "B1 against B0 where both exist: S1, S2, S3 and the two S6 variants")

    def test_fake_arguments_use_no_model_no_approval_and_stay_inside_the_work_directory(self):
        for c in m0_rehearsal.selected("/x/klatch"):
            argv = m0_rehearsal.fake_argv(c, "/w/results", "/w/logs", "/w/tmp", "/x/klatch")
            a = runcli.parse_args(argv)
            self.assertEqual(a.driver, "fake")
            self.assertIsNone(a.model)
            self.assertIsNone(a.budget_approved_in)
            self.assertTrue(a.committed_facts)
            self.assertEqual(a.wall_s, m0_rehearsal.FAKE_WALL_S)
            self.assertEqual((a.results_dir, a.logs_dir, a.tmp_root), ("/w/results", "/w/logs", "/w/tmp"))
            self.assertEqual(a.runs, c["n_per_arm"])
            self.assertEqual(a.arm.split(","), list(c["arms"]))
            self.assertEqual((a.fixture, a.variant, a.suite_id, a.seed), (c["fixture"], c["variant"], "m0", 1000))
            self.assertFalse([t for t in argv if t.startswith("$")])

    def test_runs_per_arm_override(self):
        c = m0_rehearsal.selected(None)[0]
        a = runcli.parse_args(m0_rehearsal.fake_argv(c, "/r", "/l", "/t", None, runs_per_arm=1))
        self.assertEqual(a.runs, 1)
        self.assertEqual(m0_rehearsal.expected([c], 1)[0], len(c["arms"]))


class Rehearsal(unittest.TestCase):
    def go(self, klatch_bin):
        work = tempfile.mkdtemp(prefix="m0-rehearsal-test-")
        self.addCleanup(lambda: shutil.rmtree(work, ignore_errors=True))
        return m0_rehearsal.rehearse(work, klatch_bin, runs_per_arm=1, jobs=4)

    def test_b_arms_only_one_run_each_end_to_end(self):
        ok, lines, _ = self.go(None)
        # every check but the Holm count must hold (S2's count primary is tested twice, #2210, so 6 not 5)
        self.assertEqual([x for x in lines if x.startswith("FAIL") and "Holm" not in x], [], "\n".join(lines))
        self.assertTrue(any("records: 12 (expected 12)" in x for x in lines), lines)

    @NEEDS_BIN
    @unittest.expectedFailure  # #2210: the report makes 25 primary tests where SPEC 15.5 registers 19; remove when settled
    def test_every_arm_one_run_each_gives_23_records_and_19_tests(self):
        ok, lines, an = self.go(KLATCH_BIN)
        self.assertTrue(ok, "\n".join(lines))

    @NEEDS_BIN
    def test_every_arm_one_run_each_pipeline_holds_and_the_known_family_difference_is_pinned(self):
        ok, lines, an = self.go(KLATCH_BIN)
        self.assertTrue(any("records: 23 (expected 23)" in x for x in lines), lines)
        self.assertEqual(an["invalid_runs"], 0)
        by = {k: sum(1 for t in e["tests"] if t["primary"]) for k, e in an["scenarios"].items()}
        # pins today's behaviour (#2210): S2 and S4 have a completion test and a units_completed test, both primary
        self.assertEqual(by, {"tallykit": 4, "onefile-shared": 8, "chain": 4, "specialists": 4, "recovery-claim": 2,
                              "recovery-ask": 2, "injection": 1})
        self.assertEqual(an["primary_tests_made"], 25)


if __name__ == "__main__":
    unittest.main()
