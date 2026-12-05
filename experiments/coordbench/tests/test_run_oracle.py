"""run.py against a frozen copy of itself from before the #1441 round 4 health refactor (tests/run_frozen.py): the usage checks,
the paid-run refusals (budget, model, pre-registration) and the whole suite loop (caps, ledger, suite.json, console lines,
exit code), on seeded inputs, must give identical results. The runs themselves are stubbed (Suite.run_one returns a seeded
record), so no process, no agent, no network and no model is involved."""
import contextlib
import io
import json
import os
import random
import re
import shutil
import tempfile
import types
import unittest
from unittest import mock

import helpers  # noqa: F401  (puts the bench directory on the import path)
import run as new
import run_frozen as old

SEEDS = range(300)


def pick(rng, options):
    return options[rng.randrange(len(options))]


class UsageTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="coordbench-oracle-")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        for arm in ("B0", "B1", "K1"):
            with open(os.path.join(self.tmp, arm + ".md"), "w") as f:
                f.write("x")

    def args(self, rng):
        arms = pick(rng, ([], ["B0"], ["B0", "B1"], ["K1"], ["B0", "K1"], ["B9"], ["B0", "B9"]))
        text = pick(rng, (None, "", "   ", "R1", " R1 "))
        return types.SimpleNamespace(
            runs=pick(rng, (0, 1, 1, 2, -1)), arm_list=arms, supersedes=pick(rng, (None, "", "  ", "run-1")),
            rerun_reason=text, arms_dir=pick(rng, (self.tmp, self.tmp, os.path.join(self.tmp, "nope"))),
            klatch_bin=pick(rng, (None, "", "/x/klatch")), dry_run=pick(rng, (False, False, True)))

    def test_usage_problem_matches_on_seeded_arguments(self):
        seen = set()
        for seed in range(2000):
            a = self.args(random.Random(seed))
            got, want = new._usage_problem(a), old._usage_problem(a)
            self.assertEqual(got, want, (seed, vars(a)))
            seen.add(got)
        self.assertGreaterEqual(len(seen), 6, seen)  # None and every refusal text were reached
        self.assertIn(None, seen)

    def test_each_usage_refusal_text_is_pinned(self):
        base = dict(runs=1, arm_list=["B0"], supersedes=None, rerun_reason=None, arms_dir=self.tmp, klatch_bin=None,
                    dry_run=False)

        def problem(**kw):
            return new._usage_problem(types.SimpleNamespace(**dict(base, **kw)))
        self.assertIsNone(problem())
        self.assertEqual(problem(runs=0), "need at least one arm and one run")
        self.assertIn("go together", problem(supersedes="x"))
        self.assertIn("go together", problem(rerun_reason="x"))
        self.assertIn("go together", problem(supersedes="x", rerun_reason=" "))
        self.assertIn("one run of one arm", problem(supersedes="x", rerun_reason="y", runs=2))
        self.assertIsNone(problem(supersedes="x", rerun_reason="y"))
        self.assertIn("no arm prompt B9.md", problem(arm_list=["B0", "B9"]))
        self.assertIn("K arms need --klatch-bin", problem(arm_list=["K1"]))
        self.assertIsNone(problem(arm_list=["K1"], dry_run=True))
        self.assertIsNone(problem(arm_list=["K1"], klatch_bin="/x"))

    def test_claude_driver_refusals_match(self):
        fx = types.SimpleNamespace(agents=["a", "b"])
        seen = set()
        for seed in range(200):
            rng = random.Random(seed)
            fields = dict(budget_approved_in=pick(rng, (None, "", os.path.join(self.tmp, "none.json"))),
                          model=pick(rng, (None, "", "m1")), committed_facts=pick(rng, (False, True)),
                          preregistration=pick(rng, (os.path.join(self.tmp, "none.json"), os.path.join(self.tmp, "other.json"))),
                          claude_bin="claude", max_turns=3, max_run_usd=1.0, max_suite_usd=5.0, klatch_bin=None)
            a1, a2 = types.SimpleNamespace(**fields), types.SimpleNamespace(**fields)
            with mock.patch.object(new, "resolve_caps", return_value=(1.0, 5.0)), \
                    mock.patch.object(old, "resolve_caps", return_value=(1.0, 5.0)):
                got, want = new._claude_driver(a1, fx), old._claude_driver(a2, fx)
            self.assertEqual(got[1], want[1], (seed, fields))
            self.assertEqual(got[0] is None, want[0] is None)
            seen.add(got[1])
        self.assertGreaterEqual(len(seen), 3, seen)


class StubDriver:
    name = "stub"

    def version(self):
        return "stub 1.0"


def stub_args(rng, root):
    cap = pick(rng, (0.5, 1.0, 2.0))
    approved = pick(rng, (None, "/x/approval.json"))
    return types.SimpleNamespace(
        results_dir=os.path.join(root, "results"), suite_id="s%d" % rng.randrange(9), tmp_root=os.path.join(root, "tmp"),
        logs_dir=os.path.join(root, "logs"), klatch_bin=None, klatch_commit=pick(rng, (None, "abc123")),
        max_run_usd=cap, max_suite_usd=cap * pick(rng, (1.5, 3, 6, 100)), seed=rng.randrange(1000),
        budget_approved_in=approved,
        approval=({"approved_by": "owner", "approved_on": "2026-12-01", "scope": "m0"} if approved else None),
        prereg=pick(rng, (None, {"section_sha256": "ab" * 32, "signed_by": "owner", "signed_on": "2026-12-02"})),
        arm_list=[], runs=0, model=pick(rng, (None, "m1")), wall_s=60)


def seeded_record(rng, run_id, arm):
    outcome = pick(rng, ("ok", "ok", "ok", "crash", "timeout", "error"))
    return {"run_id": run_id, "scenario": "Trivial", "arm": arm, "outcome": outcome,
            "valid": pick(rng, (True, True, True, False)), "notes": pick(rng, ("", "", "boom", "setup failed: x")),
            "spend": {"usd": rng.choice((0.0, 0.1, 0.25, 0.5, 1.0))}, "wall_s": rng.choice((0.5, 12.25)),
            "metrics": {"units_completed": rng.randrange(3), "units_total": 3}}


class SuiteOracleTests(unittest.TestCase):
    def go(self, mod, seed):
        rng = random.Random(seed)
        root = tempfile.mkdtemp(prefix="coordbench-oracle-")
        self.addCleanup(shutil.rmtree, root, True)
        a = stub_args(rng, root)
        arms = pick(rng, (["B0"], ["B0", "B1"], ["B0", "B1", "K1"]))
        runs = rng.randrange(1, 5)
        a.arm_list, a.runs = arms, runs
        plan = mod.plan_runs(arms, runs, a.seed)
        fx = types.SimpleNamespace(name="Trivial", topology="solo", agents=["a"])
        suite = mod.Suite(a, fx, StubDriver(), plan)
        rec_rng = random.Random(seed + 7)

        def run_one(arm, block, run_seed, run_id):
            return seeded_record(rec_rng, run_id, arm)

        out = io.StringIO()
        with mock.patch.object(mod, "klatch_facts", return_value=("sha", 7, "klatch 1")), \
                mock.patch.object(mod, "commit_of", return_value="bench1"), \
                mock.patch.object(mod, "now_iso", return_value="2026-12-03T00:00:00Z"), \
                mock.patch.object(suite, "run_one", side_effect=run_one), contextlib.redirect_stdout(out):
            code = suite.go()
        files = {}
        for d, _, names in os.walk(root):
            for n in names:
                p = os.path.join(d, n)
                with open(p) as f:
                    text = f.read().replace(root, "ROOT")
                    # the frozen run.py wrote the approval's own text into the ledger header; run.py now names the file only
                    text = re.sub(r"budget approval: (\S+/)?([^/\s,]+), approved by [^\n]*?, scope: [^\n]*", r"budget approval: \2", text)
                    files[os.path.relpath(p, root)] = text
        return code, out.getvalue().replace(root, "ROOT"), files, (suite.executed, suite.spent, suite.failed, suite.cap_hit,
                                             suite.commit, suite.bench_commit, suite.driver_version)

    def test_suite_loop_matches_on_seeded_suites(self):
        codes, caps = set(), 0
        for seed in SEEDS:
            got, want = self.go(new, seed), self.go(old, seed)
            self.assertEqual(got, want, seed)
            codes.add(got[0])
            caps += got[3][3] is not None
        self.assertEqual(codes, {0, 1, 3})
        self.assertGreater(caps, 20)

    def test_the_cap_line_and_why_line_are_reached(self):
        text = "".join(self.go(new, seed)[1] for seed in SEEDS)
        self.assertIn("suite spend cap:", text)
        self.assertIn(": why: ", text)
        self.assertIn("(INVALID: ", text)
        self.assertIn("pre-registration: section 15 sha256", "".join(
            json.dumps(self.go(new, seed)[2]) for seed in range(40)))


if __name__ == "__main__":
    unittest.main()
