"""Subscription billing mode (#1365): the claude driver may authenticate with CLAUDE_CODE_OAUTH_TOKEN instead of
ANTHROPIC_API_KEY. Only the fake driver runs here; no model, no network, no token handling beyond a planted sentinel that
must never reach an output file or a process argument. That the token authenticates `claude -p` in an isolated HOME and
CLAUDE_CONFIG_DIR is UNVERIFIED (the owner's one-turn check in arms/PILOT.md)."""
import json
import os
import subprocess
import tempfile
import threading
import unittest
from unittest import mock

from helpers import BENCH  # noqa: F401
import approval
import drivers
import run
import schema
from test_claude_driver import make
from test_run_fake import Base, read_json, files_under

TOKEN = "sk-ant-oat01-SENTINELTOKEN-do-not-leak"
KEY = "sk-sentinel-key-do-not-leak"
ARMS = ("B0", "B1", "B1-roles", "K1", "K2", "K3")


class Mode(unittest.TestCase):
    def test_api_key_means_api_billing(self):
        self.assertEqual(drivers.spend_route({"ANTHROPIC_API_KEY": KEY}), "api")

    def test_token_alone_means_subscription_billing(self):
        self.assertEqual(drivers.spend_route({"CLAUDE_CODE_OAUTH_TOKEN": TOKEN}), "subscription")

    def test_the_key_wins_when_both_are_set(self):
        self.assertEqual(drivers.spend_route({"ANTHROPIC_API_KEY": KEY, "CLAUDE_CODE_OAUTH_TOKEN": TOKEN}), "api")

    def test_neither_or_empty_means_none(self):
        self.assertIsNone(drivers.spend_route({}))
        self.assertIsNone(drivers.spend_route({"ANTHROPIC_API_KEY": "", "CLAUDE_CODE_OAUTH_TOKEN": ""}))


class Passthrough(unittest.TestCase):
    BASE = {"PATH": "/usr/bin", "LANG": "C", "GITHUB_TOKEN": "y", "HOME": "/Users/real"}

    def test_the_token_passes_to_the_claude_driver_when_there_is_no_key(self):
        d, _ = make()
        env = d.agent_env(dict(self.BASE, CLAUDE_CODE_OAUTH_TOKEN=TOKEN), scratch="/tmp/s")
        self.assertEqual(env["CLAUDE_CODE_OAUTH_TOKEN"], TOKEN)
        self.assertNotIn("ANTHROPIC_API_KEY", env)
        self.assertNotIn("GITHUB_TOKEN", env)

    def test_with_a_key_set_the_token_is_not_passed(self):
        d, _ = make()
        env = d.agent_env(dict(self.BASE, ANTHROPIC_API_KEY=KEY, CLAUDE_CODE_OAUTH_TOKEN=TOKEN), scratch="/tmp/s")
        self.assertEqual(env["ANTHROPIC_API_KEY"], KEY)
        self.assertNotIn("CLAUDE_CODE_OAUTH_TOKEN", env)

    def test_the_fake_driver_gets_neither(self):
        env = drivers.FakeDriver(script_path="x").agent_env(
            dict(self.BASE, ANTHROPIC_API_KEY=KEY, CLAUDE_CODE_OAUTH_TOKEN=TOKEN), scratch="/tmp/s")
        self.assertNotIn("CLAUDE_CODE_OAUTH_TOKEN", env)
        self.assertNotIn("ANTHROPIC_API_KEY", env)

    def test_no_argv_of_the_claude_driver_holds_a_credential_value(self):
        for arm in ARMS:
            d, _ = make(arm)
            argv, env = d.command(name="a", arm=arm, prompt="P", cwd="/tmp/x/clone", out_dir="/tmp/x/out")
            self.assertFalse([x for x in argv if TOKEN in x or KEY in x], arm)
            self.assertNotIn(TOKEN, json.dumps(env))


class Approval(unittest.TestCase):
    def test_billing_mode_is_optional_and_checked_when_present(self):
        d = {"approved_by": "h", "approved_on": "2020-01-01", "suite_budget_usd": 1, "per_run_cap_usd": 1, "scope": "s",
             "models": ["m"], "expires_on": "2999-01-01"}
        with tempfile.TemporaryDirectory() as t:
            def load(**kw):
                p = os.path.join(t, "a.json")
                with open(p, "w") as f:
                    json.dump(dict(d, **kw), f)
                return approval.load(p, "m", None, None, None)
            self.assertNotIn("billing_mode", load())
            self.assertEqual(load(billing_mode="subscription")["billing_mode"], "subscription")
            self.assertEqual(load(billing_mode="api")["billing_mode"], "api")
            with self.assertRaises(approval.ApprovalError):
                load(billing_mode="free")


class Recorded(Base):
    """A run whose driver is the fake one but whose billing mode is the subscription's: the record says so."""

    def fake_claude(self, mode):
        def fn(a, fx):
            a.spend_route = mode
            a.prereg = None
            return drivers.FakeDriver(os.path.abspath(fx.fake_script)), None
        return fn

    def go_mode(self, mode):
        argv = self.argv("B0", runs=1, isolation="layout")
        argv[argv.index("--driver") + 1] = "claude"
        with mock.patch.object(run, "_claude_driver", self.fake_claude(mode)):
            return self.go(argv)

    def test_subscription_run_records_the_mode_and_an_estimated_cost_not_the_token(self):
        with mock.patch.dict(os.environ, {"CLAUDE_CODE_OAUTH_TOKEN": TOKEN}):
            os.environ.pop("ANTHROPIC_API_KEY", None)
            code, out, err = self.go_mode("subscription")
        self.assertEqual(code, 0, out + err)
        (r,) = self.records()
        self.assertEqual(schema.validate_record(r), [])
        self.assertEqual(r["billing"], {"mode": "subscription", "cost_basis": "estimate, not billed"})
        self.assertTrue(r["spend"]["estimated"])
        self.assertEqual(read_json(os.path.join(self.results, "t1", "suite.json"))["billing_mode"], "subscription")

    def test_api_run_records_the_mode_and_keeps_its_cost_basis(self):
        code, out, err = self.go_mode("api")
        self.assertEqual(code, 0, out + err)
        (r,) = self.records()
        self.assertEqual(r["billing"], {"mode": "api", "cost_basis": "billed"})

    def test_a_fake_driver_run_has_no_billing_object(self):
        self.go(self.argv("B0", runs=1))
        (r,) = self.records()
        self.assertNotIn("billing", r)


class Refusal(unittest.TestCase):
    def test_a_declared_mode_that_does_not_match_the_environment_refuses(self):
        for declared, env in (("api", {"CLAUDE_CODE_OAUTH_TOKEN": TOKEN}), ("subscription", {"ANTHROPIC_API_KEY": KEY}),
                              ("api", {}), ("subscription", {})):
            why = run.route_problem(declared, env)
            self.assertIn(declared, why)
            self.assertNotIn(TOKEN, why)
            self.assertNotIn(KEY, why)

    def test_a_matching_or_undeclared_mode_is_fine(self):
        self.assertIsNone(run.route_problem("api", {"ANTHROPIC_API_KEY": KEY}))
        self.assertIsNone(run.route_problem("subscription", {"CLAUDE_CODE_OAUTH_TOKEN": TOKEN}))
        self.assertIsNone(run.route_problem(None, {"CLAUDE_CODE_OAUTH_TOKEN": TOKEN}))

    def test_no_credential_at_all_refuses_even_when_undeclared(self):
        self.assertIn("CLAUDE_CODE_OAUTH_TOKEN", run.route_problem(None, {}))


class NoLeak(Base):
    def test_no_output_file_or_process_argument_of_a_run_holds_a_credential_value(self):
        seen, stop = [], threading.Event()

        def poll():
            while not stop.is_set():
                out = subprocess.run(["ps", "-axww", "-o", "args="], stdout=subprocess.PIPE, text=True, errors="replace").stdout
                seen.extend(l for l in out.splitlines() if TOKEN in l or KEY in l)
                stop.wait(0.03)

        t = threading.Thread(target=poll)
        with mock.patch.dict(os.environ, {"CLAUDE_CODE_OAUTH_TOKEN": TOKEN, "ANTHROPIC_API_KEY": KEY}):
            t.start()
            try:
                code, out, err = self.go(self.argv("B0,B1", runs=1))
            finally:
                stop.set()
                t.join()
        self.assertEqual(code, 0, out + err)
        self.assertEqual(seen, [], "a process argument held a credential value")
        self.assertNotIn(TOKEN, out + err)
        self.assertNotIn(KEY, out + err)
        found = []
        for root in (self.results, self.logs, self.scratch):
            for p in files_under(root):
                with open(p, "rb") as f:
                    data = f.read()
                if TOKEN.encode() in data or KEY.encode() in data:
                    found.append(p)
        self.assertEqual(found, [])
        self.assertTrue(list(files_under(self.results)))


if __name__ == "__main__":
    unittest.main()
