"""The rerun of an invalid run records its reason and cites the invalid one (SPEC section 7.2; #1399 item 4).

No model, no spend, no network: the B0 arm with the fake driver, in temp directories."""
import contextlib
import io
import json
import os
import shlex
import shutil
import tempfile
import unittest
from unittest import mock

from helpers import make_record
import rerun
import run
import schema
from test_run_fake import Base


def write_record(results, rec):
    d = os.path.join(results, rec["milestone"], rec["scenario"], rec["arm"])
    os.makedirs(d, exist_ok=True)
    path = os.path.join(d, rec["run_id"] + ".json")
    with open(path, "w") as f:
        json.dump(rec, f)
    return path


class RunFlags(Base):
    def test_a_rerun_cites_the_invalid_run_and_keeps_the_reason(self):
        code, out, err = self.go(self.argv("B0", runs=1, supersedes="t0-trivial-b0-r01", rerun_reason="store creation failed"))
        self.assertEqual(code, 0, out + err)
        r = self.records("B0")[0]
        self.assertEqual(r["supersedes"], "t0-trivial-b0-r01")
        self.assertIn("rerun of t0-trivial-b0-r01: store creation failed", r["notes"])
        self.assertTrue(r["valid"])
        self.assertEqual(schema.validate_record(r), [])

    def test_a_plain_run_supersedes_nothing(self):
        self.go(self.argv("B0", runs=1))
        self.assertIsNone(self.records("B0")[0]["supersedes"])

    def test_a_reason_is_needed_with_supersedes_and_the_other_way_round(self):
        for kw in ({"supersedes": "x-r01"}, {"rerun_reason": "why"}, {"supersedes": "x-r01", "rerun_reason": "  "}):
            code, out, err = self.go(self.argv("B0", runs=1, **kw))
            self.assertEqual(code, 2, kw)
            self.assertIn("--rerun-reason", err + out)
        self.assertEqual(self.records(), [])

    def test_a_rerun_is_one_run_of_one_arm(self):
        for argv in (self.argv("B0", runs=2, supersedes="x-r01", rerun_reason="why"),
                     self.argv("B0,B1", runs=1, supersedes="x-r01", rerun_reason="why")):
            code, out, err = self.go(argv)
            self.assertEqual(code, 2)
            self.assertIn("one run of one arm", err)
        self.assertEqual(self.records(), [])


class PlanTests(unittest.TestCase):
    def setUp(self):
        self.results = tempfile.mkdtemp(prefix="coordbench-rerun-")
        self.addCleanup(lambda: shutil.rmtree(self.results, ignore_errors=True))
        self.rec = make_record(suite="m0", scenario="trivial", arm="B1", run="r02", valid=False)
        self.rec["seed"] = 1002
        self.path = write_record(self.results, self.rec)

    def test_the_plan_keeps_the_seed_and_takes_a_new_suite_and_run_id(self):
        argv = rerun.plan(self.path, "an outage lasted the whole run", self.results)
        a = run.parse_args(argv)
        self.assertEqual((a.fixture, a.arm, a.runs), ("trivial", "B1", 1))
        self.assertEqual(a.seed + 1, 1002)  # run.py adds the block number to --seed
        self.assertEqual(a.suite_id, "m0-rerun1")
        self.assertEqual(a.supersedes, "m0-trivial-b1-r02")
        self.assertEqual(a.rerun_reason, "an outage lasted the whole run")

    def test_a_valid_run_is_not_rerun(self):
        ok = write_record(self.results, make_record(suite="m0", arm="B0", valid=True))
        with self.assertRaisesRegex(rerun.RerunError, "valid"):
            rerun.plan(ok, "the result is bad", self.results)

    def test_a_blank_reason_is_refused(self):
        with self.assertRaisesRegex(rerun.RerunError, "reason"):
            rerun.plan(self.path, "   ", self.results)

    def test_an_invalid_run_is_rerun_once(self):
        first = rerun.plan(self.path, "outage", self.results)
        again = make_record(suite="m0-rerun1", scenario="trivial", arm="B1", run="r01", valid=False)
        again["supersedes"] = self.rec["run_id"]
        write_record(self.results, again)
        with self.assertRaisesRegex(rerun.RerunError, "already rerun"):
            rerun.plan(self.path, "outage again", self.results)
        self.assertIn("--suite-id", first)

    def test_the_next_suite_id_skips_one_that_exists(self):
        os.makedirs(os.path.join(self.results, "m0-rerun1"))
        a = run.parse_args(rerun.plan(self.path, "outage", self.results))
        self.assertEqual(a.suite_id, "m0-rerun2")

    def test_the_cli_prints_a_command_and_runs_nothing(self):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err), mock.patch.object(run, "main") as m:
            code = rerun.main([self.path, "--reason", "outage", "--results-dir", self.results])
        self.assertEqual(code, 0)
        m.assert_not_called()
        words = shlex.split(out.getvalue().split("run.py", 1)[1])
        self.assertIn("--supersedes", words)
        self.assertIn("m0-trivial-b1-r02", words)

    def test_the_cli_refuses_a_valid_run_with_exit_2(self):
        ok = write_record(self.results, make_record(suite="m0", arm="B0", valid=True))
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = rerun.main([ok, "--reason", "x", "--results-dir", self.results])
        self.assertEqual(code, 2)
        self.assertEqual(out.getvalue(), "")


if __name__ == "__main__":
    unittest.main()
