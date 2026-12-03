"""The pre-registration guard (#1466): the SPEC section, the sign-off record, and run.py's refusal of a paid run without it.
Fake driver, no model, nothing spent."""
import json
import os
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import metricver
import preregister
import run
from test_approval import good
from test_run_fake import Base

SPEC_PATH = os.path.join(BENCH, "SPEC.md")

HEAD = preregister.HEADING


def spec_text(body="Arms B0, B1, K1, K2. N is 10 per arm.\n", tail="## 16. Something else\n\nunrelated\n"):
    return "# Spec\n\n## 14. Before\n\ntext\n\n%s\n\n%s\n%s" % (HEAD, body, tail)


class Section(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="prereg-test-")
        self.addCleanup(lambda: __import__("shutil").rmtree(self.dir, ignore_errors=True))

    def spec(self, text):
        p = os.path.join(self.dir, "SPEC.md")
        with open(p, "w") as f:
            f.write(text)
        return p

    def test_the_section_runs_from_its_heading_to_the_next_heading(self):
        text = preregister.section_text(self.spec(spec_text()))
        self.assertTrue(text.startswith(HEAD))
        self.assertIn("N is 10 per arm", text)
        self.assertNotIn("unrelated", text)
        self.assertNotIn("## 14. Before", text)

    def test_text_outside_the_section_does_not_change_its_hash(self):
        a = preregister.section_sha256(self.spec(spec_text()))
        b = preregister.section_sha256(self.spec(spec_text(tail="## 16. Other\n\nchanged\n").replace("text\n", "other\n")))
        self.assertEqual(a, b)

    def test_a_change_inside_the_section_changes_its_hash(self):
        a = preregister.section_sha256(self.spec(spec_text()))
        b = preregister.section_sha256(self.spec(spec_text(body="Arms B0, B1, K1, K2. N is 11 per arm.\n")))
        self.assertNotEqual(a, b)

    def test_a_spec_without_the_section_is_an_error(self):
        with self.assertRaises(preregister.PreregError):
            preregister.section_text(self.spec("# Spec\n\n## 1. Purpose\n\ntext\n"))

    def test_the_real_spec_has_the_section_and_it_is_still_a_draft(self):
        text = preregister.section_text(SPEC_PATH)
        self.assertIn("DRAFT", text)
        self.assertGreater(preregister.open_items(text), 0, "the owner's numbers are marked TO DECIDE (owner)")


class Sign(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="prereg-test-")
        self.addCleanup(lambda: __import__("shutil").rmtree(self.dir, ignore_errors=True))
        self.out = os.path.join(self.dir, "preregistration.json")
        self.spec = os.path.join(self.dir, "SPEC.md")
        self.write_spec(spec_text())

    def write_spec(self, text):
        with open(self.spec, "w") as f:
            f.write(text)

    def sign(self, **kw):
        args = dict(spec_path=self.spec, out_path=self.out, name="the owner", on="2026-12-04", fixtures={"tallykit": {
            "sha256": "a" * 64, "checker_sha256": "b" * 64}})
        args.update(kw)
        return preregister.sign(**args)

    def test_sign_writes_the_hash_the_name_the_date_and_the_pinned_versions(self):
        rec = self.sign()
        with open(self.out) as f:
            on_disk = json.load(f)
        self.assertEqual(rec, on_disk)
        self.assertEqual(on_disk["section_sha256"], preregister.section_sha256(self.spec))
        self.assertEqual((on_disk["signed_by"], on_disk["signed_on"]), ("the owner", "2026-12-04"))
        self.assertEqual(on_disk["metric_version"], metricver.METRIC_VERSION)
        self.assertEqual(on_disk["fixtures"]["tallykit"]["checker_sha256"], "b" * 64)

    def test_sign_refuses_while_a_number_is_to_decide(self):
        self.write_spec(spec_text(body="The minimum effect is TO DECIDE (owner).\n"))
        with self.assertRaises(preregister.PreregError) as cm:
            self.sign()
        self.assertIn("TO DECIDE", str(cm.exception))
        self.assertFalse(os.path.exists(self.out))

    def test_sign_refuses_a_blank_name(self):
        for name in ("", "   ", None):
            with self.assertRaises(preregister.PreregError):
                self.sign(name=name)
        self.assertFalse(os.path.exists(self.out))

    def test_sign_refuses_a_bad_date(self):
        with self.assertRaises(preregister.PreregError):
            self.sign(on="yesterday")

    def test_sign_of_the_real_spec_refuses_today(self):
        with self.assertRaises(preregister.PreregError):
            preregister.sign(spec_path=SPEC_PATH, out_path=self.out, name="x", on="2026-12-04", fixtures={})
        self.assertFalse(os.path.exists(self.out))

    def test_the_cli_refuses_with_exit_2_and_writes_nothing(self):
        code = preregister.main(["sign", "--name", "x", "--spec", SPEC_PATH, "--out", self.out])
        self.assertEqual(code, 2)
        self.assertFalse(os.path.exists(self.out))


class Check(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="prereg-test-")
        self.addCleanup(lambda: __import__("shutil").rmtree(self.dir, ignore_errors=True))
        self.out = os.path.join(self.dir, "preregistration.json")
        self.spec = os.path.join(self.dir, "SPEC.md")
        with open(self.spec, "w") as f:
            f.write(spec_text())
        preregister.sign(spec_path=self.spec, out_path=self.out, name="the owner", on="2026-12-04",
                         fixtures={"tallykit": {"sha256": "a" * 64, "checker_sha256": "b" * 64}})

    def problem(self, **kw):
        args = dict(path=self.out, spec_path=self.spec, fixture=None)
        args.update(kw)
        return preregister.problem(**args)

    def test_a_signed_record_that_matches_is_accepted(self):
        self.assertIsNone(self.problem())

    def test_a_missing_record_is_refused_and_the_message_says_what_to_do(self):
        why = self.problem(path=os.path.join(self.dir, "none.json"))
        self.assertIn("pre-registration", why)
        self.assertIn("preregister.py sign", why)

    def test_a_record_that_is_not_json_or_lacks_fields_is_refused(self):
        with open(self.out, "w") as f:
            f.write("{nope")
        self.assertIn("pre-registration", self.problem())
        with open(self.out, "w") as f:
            json.dump({"section_sha256": "x"}, f)
        self.assertIn("pre-registration", self.problem())

    def test_a_section_changed_after_sign_off_is_refused(self):
        with open(self.spec, "w") as f:
            f.write(spec_text(body="Arms B0, B1, K1, K2. N is 12 per arm.\n"))
        why = self.problem()
        self.assertIn("changed", why)
        self.assertIn("sign", why)

    def test_a_missing_section_is_refused(self):
        with open(self.spec, "w") as f:
            f.write("# Spec\n")
        self.assertIn("pre-registration", self.problem())

    def test_a_changed_metric_version_is_refused(self):
        with open(self.out) as f:
            rec = json.load(f)
        rec["metric_version"] = metricver.METRIC_VERSION + 1
        with open(self.out, "w") as f:
            json.dump(rec, f)
        self.assertIn("metric version", self.problem())

    def test_a_changed_fixture_or_checker_hash_is_refused(self):
        class Fx:
            name = "tallykit"

            def __init__(self, sha, chk):
                self._s, self._c = sha, chk

            def sha256(self):
                return self._s

            def checker_sha256(self):
                return self._c
        self.assertIsNone(self.problem(fixture=Fx("a" * 64, "b" * 64)))
        self.assertIn("fixture", self.problem(fixture=Fx("c" * 64, "b" * 64)))
        self.assertIn("checker", self.problem(fixture=Fx("a" * 64, "c" * 64)))


class Main(Base):
    """run.py with the real driver: refused without a record, unaffected with the fake driver."""

    def claude_args(self, **kw):
        path = os.path.join(self.tmp, "approval.json")
        with open(path, "w") as f:
            json.dump(good(approved_on="2020-01-01", expires_on="2999-01-01"), f)
        argv = self.argv("B0", runs=1)
        argv[argv.index("--driver") + 1] = "claude"
        for flag in ("--max-run-usd", "--max-suite-usd"):
            i = argv.index(flag)
            del argv[i:i + 2]
        argv += ["--budget-approved-in", path, "--model", "claude-haiku-4-5"]
        for k, v in kw.items():
            argv += ["--" + k.replace("_", "-"), str(v)]
        return argv

    def test_a_paid_run_without_a_record_is_refused_and_nothing_is_written(self):
        code, out, err = self.go(self.claude_args())
        self.assertEqual(code, 2, err)
        self.assertIn("pre-registration", err)
        self.assertIn("preregister.py sign", err)
        self.assertFalse(os.path.exists(self.results))

    def test_the_default_record_path_is_in_the_results_dir(self):
        args = run.parse_args(self.claude_args())
        self.assertEqual(args.preregistration, os.path.join(self.results, "preregistration.json"))

    def test_a_paid_run_with_a_changed_section_is_refused(self):
        rec = os.path.join(self.tmp, "prereg.json")
        with open(rec, "w") as f:
            json.dump({"schema": 1, "section_sha256": "0" * 64, "signed_by": "x", "signed_on": "2026-12-04",
                       "metric_version": metricver.METRIC_VERSION, "fixtures": {}}, f)
        code, out, err = self.go(self.claude_args(preregistration=rec))
        self.assertEqual(code, 2)
        self.assertIn("changed", err)

    def test_an_approval_problem_is_still_reported_first(self):
        argv = self.claude_args()
        argv[argv.index("--model") + 1] = "claude-sonnet-4-5"
        code, out, err = self.go(argv)
        self.assertEqual(code, 2)
        self.assertIn("claude-sonnet-4-5", err)

    def test_a_fake_run_needs_no_record(self):
        code, out, err = self.go(self.argv("B0", runs=1))
        self.assertNotIn("pre-registration", err)
        self.assertEqual(code, 0, err)


if __name__ == "__main__":
    unittest.main()
