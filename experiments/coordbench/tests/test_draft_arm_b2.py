"""The draft arm B2 (#1463) runs in the harness under the fake driver and passes the arm parity check, without any file in arms/ changing.

`--draft-arms-dir DIR` makes an arm that is not in arms/ available from DIR (a draft); it is refused with --driver claude, so a draft
can never be run for real, and a draft file may not shadow a file of arms/. draftarms.py also runs the real parity check with the
draft arm counted as a base arm. Nothing here uses a model, the network or a credential."""
import contextlib
import io
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

from helpers import BENCH
import draftarms
import run
import schema

ARMS = os.path.join(BENCH, "arms")
DRAFT = os.path.join(BENCH, "arms-draft")


class Merge(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="draftarms-")
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)

    def test_merged_dir_has_the_pinned_arms_and_the_draft(self):
        dest = draftarms.merge(ARMS, DRAFT, os.path.join(self.tmp, "m"))
        names = set(os.listdir(dest))
        self.assertIn("B2.md", names)
        self.assertIn("common.md", names)
        self.assertIn("B1.md", names)
        self.assertFalse(os.path.exists(os.path.join(ARMS, "B2.md")), "arms/ is untouched")

    def test_a_draft_may_not_shadow_a_pinned_file(self):
        d = os.path.join(self.tmp, "draft")
        os.mkdir(d)
        with open(os.path.join(d, "B1.md"), "w") as f:
            f.write("not the real B1")
        with self.assertRaises(draftarms.DraftError):
            draftarms.merge(ARMS, d, os.path.join(self.tmp, "m"))


class Parity(unittest.TestCase):
    def test_b2_passes_the_parity_check(self):
        problems, report = draftarms.parity(ARMS, DRAFT, ("B2",), 0.15)
        self.assertEqual(problems, [])
        self.assertTrue(any("B2" in l for l in report))

    def test_a_padded_draft_fails(self):
        tmp = tempfile.mkdtemp(prefix="draftarms-pad-")
        self.addCleanup(shutil.rmtree, tmp, ignore_errors=True)
        shutil.copy(os.path.join(DRAFT, "B2.md"), tmp)
        with open(os.path.join(tmp, "B2.md"), "a") as f:
            f.write(" more" * 200)
        problems, _ = draftarms.parity(ARMS, tmp, ("B2",), 0.15)
        self.assertTrue(any(p.startswith("B2 is") for p in problems), problems)

    def test_parity_does_not_leave_the_check_changed(self):
        import check_parity as cp
        before = cp.BASE_ARMS
        draftarms.parity(ARMS, DRAFT, ("B2",), 0.15)
        self.assertEqual(cp.BASE_ARMS, before)

    def test_cli_exit_codes(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            self.assertEqual(draftarms.main(["parity", "--draft-arms-dir", DRAFT, "--arm", "B2"]), 0)
        self.assertIn("OK", out.getvalue())


class FakeRun(unittest.TestCase):
    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="coordbench-b2-"))
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        home = os.path.join(self.tmp, "home")
        os.mkdir(home)
        p = mock.patch.dict(os.environ, {"HOME": home, "ANTHROPIC_API_KEY": "sk-sentinel-123"})
        p.start()
        self.addCleanup(p.stop)
        self.results = os.path.join(self.tmp, "results")
        os.mkdir(os.path.join(self.tmp, "scratch"))

    def argv(self, *extra, driver="fake"):
        return ["--fixture", "trivial", "--arm", "B2", "--runs", "1", "--driver", driver, "--suite-id", "t1",
                "--results-dir", self.results, "--logs-dir", os.path.join(self.tmp, "logs"),
                "--tmp-root", os.path.join(self.tmp, "scratch"), "--seed", "100", "--poll-s", "0.2",
                "--max-run-usd", "5", "--max-suite-usd", "50", "--wall-s", "60"] + list(extra)

    def go(self, argv):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = run.main(argv)
        return code, out.getvalue(), err.getvalue()

    def test_b2_is_refused_without_the_draft_flag(self):
        code, _, err = self.go(self.argv())
        self.assertEqual(code, 2)
        self.assertIn("no arm prompt B2.md", err)

    def test_a_fake_run_of_b2_completes_with_a_valid_record(self):
        code, out, err = self.go(self.argv("--draft-arms-dir", DRAFT))
        self.assertEqual(code, 0, out + err)
        path = os.path.join(self.results, "t1", "trivial", "B2", "t1-trivial-b2-r01.json")
        with open(path) as f:
            r = json.load(f)
        self.assertEqual(schema.validate_record(r), [])
        self.assertEqual((r["arm"], r["outcome"], r["valid"]), ("B2", "ok", True))
        self.assertTrue(r["arm_text_version"].endswith("+draft"), r["arm_text_version"])
        self.assertEqual((r["metrics"]["units_total"], r["metrics"]["units_completed"]), (2, 2))
        self.assertRegex(r["arm_text_sha256"], r"^[0-9a-f]{64}$")

    def test_b2_gets_no_board_and_no_messaging_tools(self):
        import drivers
        d = drivers.ClaudeDriver("claude", "m", 10, 1.0, None)
        self.assertNotIn("SendMessage", d.allowed_tools("B2"))
        self.assertIn("Bash(sleep:*)", d.allowed_tools("B2"))
        self.assertEqual(d.settings_for("B2")["crossSessionInbound"], "refuse")

    def test_a_draft_can_never_run_with_real_agents(self):
        code, _, err = self.go(self.argv("--draft-arms-dir", DRAFT, "--model", "m", driver="claude"))
        self.assertEqual(code, 2)
        self.assertIn("draft", err)

    def test_the_temporary_arms_dir_is_removed(self):
        before = set(os.listdir(tempfile.gettempdir()))
        self.go(self.argv("--draft-arms-dir", DRAFT))
        left = [n for n in set(os.listdir(tempfile.gettempdir())) - before if n.startswith("cb-draft-arms-")]
        self.assertEqual(left, [])


if __name__ == "__main__":
    unittest.main()
