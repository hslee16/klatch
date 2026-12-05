"""The cumulative whole-plan spend cap (#1380, owner decision 2026-12-05): --plan-spend-file and --max-plan-usd carry the spend
across run.py calls, a call refuses to start a run that could take the plan over the cap, a missing or corrupt spend file is
refused and never reset, and two calls that share a suite id keep both calls in suite.json. Fake driver, nothing is spent."""
import json
import os
import unittest

from helpers import BENCH  # noqa: F401
import approval
import planspend
import runcli
from test_run_fake import Base, read_json


class PlanBase(Base):
    def setUp(self):
        super().setUp()
        self.spend = os.path.join(self.tmp, "plan-spend.json")

    def init(self, spent=0.0):
        planspend.init(self.spend)
        if spent:
            planspend.add(self.spend, spent, "seed")

    def plan_argv(self, cap, runs=2, cost=0.9, run_cap=1.0, **kw):
        self.cost_script = self.script(a=[{"op": "cost", "usd": cost}, {"op": "final", "text": "DONE a"}])
        return self.argv("B0", runs=runs, fake_script=self.cost_script, max_run_usd=run_cap, max_suite_usd=50,
                         plan_spend_file=self.spend, max_plan_usd=cap, **kw)

    def spent(self):
        return planspend.load(self.spend)["spent_usd"]


class SpendFile(PlanBase):
    def test_init_creates_a_zero_file_and_refuses_to_overwrite(self):
        planspend.init(self.spend)
        self.assertEqual(self.spent(), 0.0)
        with self.assertRaises(planspend.PlanSpendError):
            planspend.init(self.spend)

    def test_add_accumulates_and_records_each_entry(self):
        self.init()
        planspend.add(self.spend, 1.5, "one")
        planspend.add(self.spend, 0.25, "two")
        d = planspend.load(self.spend)
        self.assertAlmostEqual(d["spent_usd"], 1.75)
        self.assertEqual([e["label"] for e in d["entries"]], ["one", "two"])

    def test_a_missing_file_is_an_error_not_a_zero(self):
        with self.assertRaises(planspend.PlanSpendError):
            planspend.load(self.spend)
        with self.assertRaises(planspend.PlanSpendError):
            planspend.add(self.spend, 1.0, "x")
        self.assertFalse(os.path.exists(self.spend))

    def test_corrupt_files_are_errors(self):
        bad = ["", "not json", "[]", '{"schema": 1}', '{"schema": 1, "spent_usd": "3", "entries": []}',
               '{"schema": 1, "spent_usd": -1, "entries": []}', '{"schema": 9, "spent_usd": 1, "entries": []}',
               '{"schema": 1, "spent_usd": true, "entries": []}', '{"schema": 1, "spent_usd": NaN, "entries": []}']
        for text in bad:
            with open(self.spend, "w") as f:
                f.write(text)
            with self.assertRaises(planspend.PlanSpendError, msg=text):
                planspend.load(self.spend)
            with self.assertRaises(planspend.PlanSpendError, msg=text):
                planspend.add(self.spend, 1.0, "x")
            with open(self.spend) as f:
                self.assertEqual(f.read(), text)  # never rewritten


class AcrossCalls(PlanBase):
    def test_the_second_call_sees_the_first_calls_spend(self):
        self.init()
        code, out, err = self.go(self.plan_argv(cap=3.0))
        self.assertEqual(code, 0, out + err)
        self.assertAlmostEqual(self.spent(), 1.8, places=6)
        code, out, err = self.go(self.plan_argv(cap=3.0))  # 1.8 spent + 1.0 per-run cap fits once, 2.7 + 1.0 does not
        self.assertEqual(code, 3, out + err)
        self.assertAlmostEqual(self.spent(), 2.7, places=6)
        self.assertIn("plan spend cap", out)
        meta = read_json(os.path.join(self.results, "t1", "suite.json"))
        self.assertEqual(meta["cap_hit"]["reason"], "plan-cap")
        self.assertEqual(meta["executed"], 1)
        self.assertEqual(len(meta["not_run"]), 1)

    def test_a_run_that_could_exceed_the_plan_cap_does_not_start(self):
        self.init(spent=2.5)
        code, out, err = self.go(self.plan_argv(cap=3.0, run_cap=1.0))  # remaining 0.5 is below the per-run cap
        self.assertEqual(code, 3, out + err)
        self.assertEqual(self.records(), [])
        self.assertAlmostEqual(self.spent(), 2.5)
        self.assertFalse(os.path.exists(os.path.join(self.results, "t1")))  # refused before anything was written

    def test_remaining_equal_to_the_per_run_cap_is_allowed(self):
        self.init(spent=2.0)
        code, out, err = self.go(self.plan_argv(cap=3.0, runs=1, run_cap=1.0))
        self.assertEqual(code, 0, out + err)
        self.assertAlmostEqual(self.spent(), 2.9, places=6)

    def test_a_plan_already_over_its_cap_refuses(self):
        self.init(spent=5.0)
        code, out, err = self.go(self.plan_argv(cap=3.0))
        self.assertEqual(code, 3, out + err)
        self.assertEqual(self.records(), [])

    def test_a_missing_spend_file_is_refused_and_not_created(self):
        code, out, err = self.go(self.plan_argv(cap=3.0))
        self.assertEqual(code, 2, out + err)
        self.assertIn("plan spend", err)
        self.assertFalse(os.path.exists(self.spend))
        self.assertEqual(self.records(), [])

    def test_a_corrupt_spend_file_is_refused_and_left_as_it_was(self):
        with open(self.spend, "w") as f:
            f.write('{"schema": 1, "spent_usd": "lots"')
        code, out, err = self.go(self.plan_argv(cap=3.0))
        self.assertEqual(code, 2, out + err)
        self.assertEqual(self.records(), [])
        with open(self.spend) as f:
            self.assertEqual(f.read(), '{"schema": 1, "spent_usd": "lots"')

    def test_the_two_flags_go_together(self):
        self.init()
        for kw in ({"plan_spend_file": self.spend}, {"max_plan_usd": 3.0}):
            code, out, err = self.go(self.argv("B0", runs=1, **kw))
            self.assertEqual(code, 2, out + err)
            self.assertIn("--plan-spend-file and --max-plan-usd go together", err)

    def test_a_non_positive_plan_cap_is_refused(self):
        self.init()
        code, out, err = self.go(self.plan_argv(cap=0))
        self.assertEqual(code, 2, out + err)

    def test_a_dry_run_names_the_plan_cap_and_touches_nothing(self):
        self.init(spent=1.0)
        before = os.stat(self.spend).st_mtime_ns
        code, out, err = self.go(self.plan_argv(cap=3.0) + ["--dry-run"])
        self.assertEqual(code, 0, out + err)
        self.assertIn("plan cap: 3.00 USD", out)
        self.assertIn("1.00 USD spent so far", out)
        self.assertEqual(os.stat(self.spend).st_mtime_ns, before)

    def test_the_ledger_header_and_suite_json_name_the_plan_cap(self):
        self.init()
        self.go(self.plan_argv(cap=10.0, runs=1))
        meta = read_json(os.path.join(self.results, "t1", "suite.json"))
        self.assertEqual(meta["plan_cap"]["max_usd"], 10.0)
        self.assertEqual(meta["plan_cap"]["spend_file"], self.spend)
        with open(os.path.join(self.results, "LEDGER.md")) as f:
            self.assertIn("plan cap 10.00 USD", f.read())

    def test_without_the_flags_nothing_changes(self):
        code, out, err = self.go(self.argv("B0", runs=1))
        self.assertEqual(code, 0, out + err)
        meta = read_json(os.path.join(self.results, "t1", "suite.json"))
        self.assertNotIn("plan_cap", meta)
        self.assertNotIn("calls", meta)


class SharedSuiteId(PlanBase):
    def test_two_calls_with_one_suite_id_keep_both_in_suite_json(self):
        code, out, err = self.go(self.argv("B0", runs=1))
        self.assertEqual(code, 0, out + err)
        code, out, err = self.go(self.argv("B1", runs=2))
        self.assertEqual(code, 0, out + err)
        meta = read_json(os.path.join(self.results, "t1", "suite.json"))
        self.assertEqual([c["arms"] for c in meta["calls"]], [["B0"], ["B1"]])
        self.assertEqual([c["executed"] for c in meta["calls"]], [1, 2])
        self.assertEqual(meta["arms"], ["B1"])  # the top level is still the latest call
        self.assertNotIn("calls", meta["calls"][0])

    def test_a_third_call_appends_and_never_drops_one(self):
        for arms in ("B0", "B1", "B0"):
            self.assertEqual(self.go(self.argv(arms, runs=1))[0], 0)
        meta = read_json(os.path.join(self.results, "t1", "suite.json"))
        self.assertEqual(len(meta["calls"]), 3)

    def test_a_corrupt_suite_json_is_refused_not_overwritten(self):
        os.makedirs(os.path.join(self.results, "t1"))
        p = os.path.join(self.results, "t1", "suite.json")
        with open(p, "w") as f:
            f.write("{broken")
        code, out, err = self.go(self.argv("B0", runs=1))
        self.assertEqual(code, 2, out + err)
        with open(p) as f:
            self.assertEqual(f.read(), "{broken")
        self.assertEqual(self.records(), [])


class ApprovalPlanBudget(PlanBase):
    def approval_file(self, **kw):
        d = {"approved_by": "owner", "approved_on": "2026-12-05", "suite_budget_usd": 50.0, "per_run_cap_usd": 5.0, "scope": "m0",
             "models": ["m"], "expires_on": "2999-01-01"}
        d.update(kw)
        p = os.path.join(self.tmp, "approval.json")
        with open(p, "w") as f:
            json.dump(d, f)
        return p

    def load(self, p, plan_cap=None):
        return approval.load(p, "m", None, None, None, plan_cap=plan_cap)

    def test_plan_budget_is_optional_and_read_when_present(self):
        self.assertIsNone(self.load(self.approval_file())["plan_budget_usd"])
        self.assertEqual(self.load(self.approval_file(plan_budget_usd=120.0))["plan_budget_usd"], 120.0)

    def test_plan_budget_must_be_a_number_not_below_the_per_run_cap(self):
        for bad in ("<FILL>", 0, -3, True, 4.0):
            with self.assertRaises(approval.ApprovalError, msg=bad):
                self.load(self.approval_file(plan_budget_usd=bad))

    def test_a_command_line_plan_cap_above_the_approved_budget_is_refused(self):
        with self.assertRaises(approval.ApprovalError):
            self.load(self.approval_file(plan_budget_usd=100.0), plan_cap=100.5)
        self.assertEqual(self.load(self.approval_file(plan_budget_usd=100.0), plan_cap=90.0)["plan_usd"], 90.0)
        self.assertEqual(self.load(self.approval_file(plan_budget_usd=100.0))["plan_usd"], 100.0)

    def test_parse_args_knows_the_flags(self):
        a = runcli.parse_args(["--fixture", "trivial", "--suite-id", "x", "--plan-spend-file", "/p", "--max-plan-usd", "9.5"])
        self.assertEqual((a.plan_spend_file, a.max_plan_usd), ("/p", 9.5))
        a = runcli.parse_args(["--fixture", "trivial", "--suite-id", "x"])
        self.assertEqual((a.plan_spend_file, a.max_plan_usd), (None, None))


if __name__ == "__main__":
    unittest.main()
