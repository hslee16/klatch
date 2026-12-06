"""The B1 pilot launcher (#1365): it refuses without the human's approval file and never runs anything itself in these
tests. The runner is a stub, so nothing is started and nothing is spent."""
import contextlib
import datetime
import io
import json
import os
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import pilot_b1
import run

TODAY = datetime.date(2026, 12, 5)
MODEL = "claude-haiku-4-5-20251001"


def good(**kw):
    d = {"approved_by": "the human", "approved_on": "2026-12-04", "suite_budget_usd": 3.0, "per_run_cap_usd": 1.0,
         "scope": "The B1 pilot on S4 (#1365).", "models": [MODEL], "expires_on": "2026-12-12",
         "pilot_id": pilot_b1.PILOT_ID, "other_sessions_closed_by": "the human", "other_sessions_closed_on": "2026-12-05",
         "billing_mode": "api"}
    d.update(kw)
    return d


class Stub:
    def __init__(self):
        self.calls = []

    def __call__(self, argv):
        self.calls.append(argv)
        return 0


class Launcher(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="pilot-b1-test-")
        self.addCleanup(lambda: __import__("shutil").rmtree(self.dir, ignore_errors=True))
        self.stub = Stub()

    def write(self, data, raw=None):
        p = os.path.join(self.dir, "pilot-approval.json")
        with open(p, "w") as f:
            f.write(raw if raw is not None else json.dumps(data))
        return p

    def launch(self, path, extra=(), model=MODEL, env=None):
        argv = ["--model", model, "--logs-dir", os.path.join(self.dir, "logs")]
        if path:
            argv += ["--pilot-approval", path]
        err = io.StringIO()
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
            code = pilot_b1.main(argv + list(extra), runner=self.stub, today=TODAY,
                                   env={"ANTHROPIC_API_KEY": "k"} if env is None else env)
        return code, err.getvalue()

    def refused(self, path, text, **kw):
        code, err = self.launch(path, **kw)
        self.assertEqual(code, 2, err)
        self.assertIn(text, err)
        self.assertEqual(self.stub.calls, [], "a refused launch must start nothing")

    def test_refuses_without_the_file_argument(self):
        self.refused(None, "--pilot-approval")

    def test_refuses_a_file_that_does_not_exist(self):
        self.refused(os.path.join(self.dir, "nope.json"), "cannot read")

    def test_refuses_a_file_that_is_not_json(self):
        self.refused(self.write(None, raw="not json"), "cannot read")

    def test_refuses_an_expired_budget_approval(self):
        self.refused(self.write(good(expires_on="2026-12-04")), "expired")

    def test_refuses_a_model_that_is_not_approved(self):
        self.refused(self.write(good(models=["claude-sonnet-4-5"])), "not in the approved models")

    def test_refuses_a_file_for_another_pilot(self):
        self.refused(self.write(good(pilot_id="b1-on-s3-1365")), "pilot_id")

    def test_refuses_a_file_with_no_pilot_id(self):
        d = good()
        del d["pilot_id"]
        self.refused(self.write(d), "pilot_id")

    def test_refuses_when_the_sessions_condition_is_not_recorded(self):
        for field in ("other_sessions_closed_by", "other_sessions_closed_on"):
            with self.subTest(field=field):
                d = good()
                del d[field]
                self.refused(self.write(d), field)

    def test_refuses_an_empty_closed_by(self):
        self.refused(self.write(good(other_sessions_closed_by="  ")), "other_sessions_closed_by")

    def test_refuses_a_stale_sessions_confirmation(self):
        self.refused(self.write(good(other_sessions_closed_on="2026-12-04")), "other_sessions_closed_on")

    def test_refuses_a_sessions_confirmation_from_the_future(self):
        self.refused(self.write(good(other_sessions_closed_on="2026-12-06")), "other_sessions_closed_on")

    def test_refuses_a_malformed_sessions_date(self):
        self.refused(self.write(good(other_sessions_closed_on="today")), "other_sessions_closed_on")

    def test_refuses_a_missing_or_unknown_billing_mode(self):
        d = good()
        del d["billing_mode"]
        self.refused(self.write(d), "billing_mode")
        self.refused(self.write(good(billing_mode="free")), "billing_mode")

    def test_refuses_when_the_declared_mode_does_not_match_the_environment(self):
        sub = {"CLAUDE_CODE_OAUTH_TOKEN": "tok-sentinel"}
        self.refused(self.write(good(billing_mode="api")), "billing_mode", env=sub)
        self.refused(self.write(good(billing_mode="subscription")), "billing_mode")
        self.refused(self.write(good(billing_mode="subscription")), "billing_mode", env={})
        self.refused(self.write(good(billing_mode="api")), "billing_mode", env={})

    def test_a_refusal_never_prints_a_credential_value(self):
        code, err = self.launch(self.write(good(billing_mode="api")), env={"CLAUDE_CODE_OAUTH_TOKEN": "tok-sentinel"})
        self.assertNotIn("tok-sentinel", err)

    def waived(self, **kw):
        d = good(other_sessions_waived_by="the human", other_sessions_waived_on="2026-12-05")
        del d["other_sessions_closed_by"], d["other_sessions_closed_on"]
        d.update(kw)
        return d

    def test_a_same_day_waiver_replaces_the_closed_sessions_word(self):
        code, err = self.launch(self.write(self.waived()), extra=["--claude-bin", "claude"])
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.stub.calls), 1)

    def test_a_waiver_needs_a_name_and_todays_date(self):
        self.refused(self.write(self.waived(other_sessions_waived_by=" ")), "other_sessions")
        self.refused(self.write(self.waived(other_sessions_waived_on="2026-12-04")), "other_sessions_waived_on")
        d = self.waived()
        del d["other_sessions_waived_on"]
        self.refused(self.write(d), "other_sessions")

    def test_a_waiver_records_how_many_other_claude_processes_were_seen(self):
        path = self.write(self.waived())
        err = io.StringIO()
        with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
            code = pilot_b1.main(["--model", MODEL, "--logs-dir", os.path.join(self.dir, "logs"), "--pilot-approval", path],
                                 runner=self.stub, today=TODAY, env={"ANTHROPIC_API_KEY": "k"}, sessions=lambda: 3)
        self.assertEqual(code, 0, err.getvalue())
        with open(os.path.join(self.dir, "logs", "pilot-sessions.txt")) as f:
            text = f.read()
        self.assertIn("waived by the human", text)
        self.assertIn("3 other claude processes", text)

    def test_the_closed_sessions_word_still_works_and_writes_no_waiver_note(self):
        code, err = self.launch(self.write(good()))
        self.assertEqual(code, 0, err)
        self.assertFalse(os.path.exists(os.path.join(self.dir, "logs", "pilot-sessions.txt")))

    def test_the_unregistered_flag_is_passed_only_when_the_owner_wrote_it(self):
        self.launch(self.write(good()))
        self.assertNotIn("--unregistered-pilot", self.stub.calls[0])
        self.stub.calls.clear()
        self.launch(self.write(good(pilot_without_preregistration=True)))
        self.assertIn("--unregistered-pilot", self.stub.calls[0])

    def test_the_unregistered_flag_must_be_exactly_true(self):
        self.refused(self.write(good(pilot_without_preregistration="yes")), "pilot_without_preregistration")

    def test_a_subscription_file_with_the_token_alone_launches(self):
        code, err = self.launch(self.write(good(billing_mode="subscription")), env={"CLAUDE_CODE_OAUTH_TOKEN": "tok-sentinel"})
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.stub.calls), 1)

    def test_a_good_file_builds_the_run_py_command_and_runs_it_once(self):
        path = self.write(good())
        code, err = self.launch(path)
        self.assertEqual(code, 0, err)
        self.assertEqual(len(self.stub.calls), 1)
        argv = self.stub.calls[0]
        self.assertTrue(argv[1].endswith("run.py"))
        flag = lambda name: argv[argv.index(name) + 1]  # noqa: E731
        self.assertEqual(flag("--fixture"), "specialists")
        self.assertEqual(flag("--arm"), "B1")
        self.assertEqual(flag("--runs"), "1")
        self.assertEqual(flag("--driver"), "claude")
        self.assertEqual(flag("--model"), MODEL)
        self.assertEqual(flag("--budget-approved-in"), path)
        self.assertEqual(flag("--suite-id"), "pilot-b1-s4-1365")

    def test_the_caps_come_from_the_approval_and_the_scenario_file_only(self):
        self.launch(self.write(good()))
        argv = self.stub.calls[0]
        self.assertNotIn("--max-run-usd", argv)
        self.assertNotIn("--max-suite-usd", argv)
        with open(os.path.join(BENCH, "scenarios", "s4.json")) as f:
            caps = json.load(f)["caps"]
        self.assertEqual(argv[argv.index("--wall-s") + 1], str(caps["wall_s"]))
        self.assertEqual(argv[argv.index("--max-turns") + 1], str(caps["max_turns_per_agent"]))

    def test_dry_run_is_passed_on(self):
        self.launch(self.write(good()), extra=["--dry-run"])
        self.assertIn("--dry-run", self.stub.calls[0])

    def test_the_command_is_one_run_py_accepts(self):
        # the launcher's command with the driver swapped for the fake one plans the same run and spends nothing
        argv = pilot_b1.build_command(good(), model=MODEL, approval_path="x.json", logs_dir=self.dir, claude_bin="claude",
                                      arm_text_version="proposed-2", preregistration=None, dry_run=True)
        args = argv[2:]
        args[args.index("--driver") + 1] = "fake"
        for flag in ("--budget-approved-in", "--model", "--claude-bin"):
            i = args.index(flag)
            del args[i:i + 2]
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = run.main(args)
        self.assertEqual(code, 0)
        self.assertIn("arms B1", out.getvalue())
        self.assertIn("3 agents per run", out.getvalue())


class Doc(unittest.TestCase):
    def test_pilot_md_documents_the_launcher_and_the_condition(self):
        with open(os.path.join(BENCH, "arms", "PILOT.md")) as f:
            text = f.read()
        self.assertIn("B1 on S4", text)
        self.assertIn("pilot_b1.py", text)
        self.assertIn("other_sessions_closed_on", text)
        self.assertNotIn("need not be closed", text)

    def test_pilot_md_documents_subscription_mode_and_no_longer_requires_a_key(self):
        with open(os.path.join(BENCH, "arms", "PILOT.md")) as f:
            text = f.read()
        self.assertIn("CLAUDE_CODE_OAUTH_TOKEN", text)
        self.assertIn("billing_mode", text)
        self.assertIn("claude setup-token", text)
        self.assertIn("UNVERIFIED", text)
        self.assertNotIn("not a subscription login", text)


if __name__ == "__main__":
    unittest.main()
