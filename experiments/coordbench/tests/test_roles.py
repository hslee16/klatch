"""The role launcher (#1421): arms K3 and B1-roles start an integrator and a supervisor besides the workers, each its own
agent process in the run, with its own cost line in the run record. Fake agents only: no model, no spend.

This module is the parts that need no run: prompts, driver commands, the restart script, settings, report and schema.
The runs are in test_roles_runs.py, the shared scripts in roles_support.py.
"""
import json
import os
import subprocess
import unittest

from helpers import BENCH  # noqa: F401
import drivers
import report
import roles
import run
import schema
from roles_support import ARMS


class TestPrompts(unittest.TestCase):
    def build(self, arm, name="a"):
        return run.build_prompt(ARMS, arm, name=name, team=["a", "b"], task="DO THE THING", workdir="/w/" + name,
                                test_command="python3 -m unittest", klatch_bin="/opt/k/klatch", room="lobby",
                                max_turns=30, max_minutes=20)

    def test_a_role_arm_worker_gets_the_base_arm_text_and_its_own_section_only(self):
        for arm, base, marker in (("K3", "K2", "/opt/k/klatch"), ("B1-roles", "B1", "SendMessage")):
            text = self.build(arm)
            self.assertIn("ready: BRANCH", text)
            self.assertNotIn("You are `integrator`", text, arm)
            self.assertNotIn("You are `supervisor`", text, arm)
            self.assertNotIn("{{", text)
            self.assertIn(marker, text)
            self.assertIn("Telling others what you are doing:", text, "the base arm text is part of the worker prompt")
            self.assertGreater(len(text), len(self.build(base)))

    def test_the_role_prompts_are_the_arm_file_sections_filled(self):
        for arm in ("K3", "B1-roles"):
            for role in roles.ROLES:
                text = roles.role_prompt(ARMS, arm, role, name=role, workers=["a", "b"], workdir="/w/" + role,
                                         test_command="T-CMD", klatch_bin="/opt/k/klatch", room="lobby",
                                         restart_command="python3 /x/restart_member.py", max_turns=30, max_minutes=20)
                self.assertIn("You are `%s`" % role, text)
                self.assertNotIn("{{", text)
                self.assertNotIn("<!--", text)
                other = "supervisor" if role == "integrator" else "integrator"
                self.assertNotIn("You are `%s`" % other, text)
                self.assertIn("/w/%s" % role, text)
                self.assertIn("a, b", text)
        k3 = roles.role_prompt(ARMS, "K3", "integrator", "integrator", ["a"], "/w", "T-CMD", "/opt/k/klatch", "lobby", "", 30, 20)
        self.assertIn("/opt/k/klatch wait lobby", k3)
        self.assertIn("T-CMD", k3)
        sup = roles.role_prompt(ARMS, "B1-roles", "supervisor", "supervisor", ["a"], "/w", "T", None, "lobby",
                                "python3 /x/restart_member.py", 30, 20)
        self.assertIn("python3 /x/restart_member.py", sup)
        for word in ("klatch", "lobby"):
            self.assertNotIn(word, sup.lower(), "no klatch word in a B-arm role prompt")

    def test_the_two_role_arms_get_the_same_frame_around_their_sections(self):
        frames = []
        for arm in ("K3", "B1-roles"):
            text = roles.role_prompt(ARMS, arm, "integrator", "integrator", ["a", "b"], "/w", "T", "/k", "lobby", "", 30, 20)
            frames.append(text.split("You are `integrator`")[0])
        self.assertEqual(frames[0], frames[1])


class TestDriverCommands(unittest.TestCase):
    def setUp(self):
        self.d = drivers.ClaudeDriver("claude", "model-x", 40, 1.0, klatch_bin="/opt/k/klatch")

    def cmd(self, arm, **kw):
        argv, _ = self.d.command("integrator", arm, "PROMPT", "/w", "/out", **kw)
        return argv

    def value(self, argv, flag):
        return argv[argv.index(flag) + 1]

    def test_a_role_member_cannot_edit_files_and_a_worker_can(self):
        role = self.cmd("K3", role="integrator")
        tools = role[role.index("--allowedTools") + 1:role.index("--max-budget-usd")]
        for t in ("Edit", "Write"):
            self.assertNotIn(t, tools)
        self.assertIn("Read", tools)
        self.assertIn("Bash(/opt/k/klatch:*)", tools)
        worker = self.cmd("K3")
        self.assertIn("Edit", worker)

    def test_a_role_member_has_its_own_budget_model_and_turn_cap(self):
        argv = self.cmd("K3", role="supervisor", max_usd=0.4, model="model-y", max_turns=12)
        self.assertEqual(self.value(argv, "--max-budget-usd"), "0.40")
        self.assertEqual(self.value(argv, "--model"), "model-y")
        self.assertEqual(self.value(argv, "--max-turns"), "12")
        self.assertEqual(self.value(self.cmd("K3"), "--model"), "model-x")
        self.assertEqual(self.value(self.cmd("K3"), "--max-budget-usd"), "1.00")

    def test_b1_roles_has_messaging_and_sleep_like_b1_and_k3_has_neither(self):
        b = self.cmd("B1-roles", role="integrator")
        self.assertIn("SendMessage", b)
        self.assertIn("ListAgents", b)
        self.assertIn("Bash(sleep:*)", b)
        self.assertEqual(json.loads(self.value(b, "--settings")), {"crossSessionInbound": "accept"})
        k = self.cmd("K3", role="integrator")
        self.assertNotIn("SendMessage", k[k.index("--allowedTools"):k.index("--max-budget-usd")])
        self.assertEqual(json.loads(self.value(k, "--settings"))["crossSessionInbound"], "refuse")
        self.assertNotIn("Bash(/opt/k/klatch:*)", self.cmd("B1-roles", role="supervisor"))

    def test_the_fake_driver_names_the_role(self):
        fd = drivers.FakeDriver("/s.json", "/k", "lobby")
        argv, _ = fd.command("supervisor", "K3", "P", "/w", "/out", role="supervisor")
        self.assertEqual(argv[argv.index("--role") + 1], "supervisor")
        argv, _ = fd.command("a", "K3", "P", "/w", "/out")
        self.assertNotIn("--role", argv)


class TestRestartScript(unittest.TestCase):
    def test_a_request_is_a_file_the_harness_answers(self):
        import tempfile
        import threading
        d = tempfile.mkdtemp(prefix="rs-")
        self.addCleanup(lambda: __import__("shutil").rmtree(d, ignore_errors=True))
        with open(os.path.join(d, "workers"), "w") as f:
            f.write("a\nc\n")
        script = os.path.join(BENCH, "restart_member.py")
        env = dict(os.environ, COORDBENCH_RESTART_DIR=d)

        def answer():
            import time
            for _ in range(100):
                if os.path.exists(os.path.join(d, "c.request")):
                    with open(os.path.join(d, "c.result"), "w") as f:
                        f.write("started: c-2\n")
                    return
                time.sleep(0.05)
        t = threading.Thread(target=answer)
        t.start()
        p = subprocess.run(["python3", script, "c", "--wait-s", "10"], env=env, stdout=subprocess.PIPE, text=True)
        t.join()
        self.assertEqual(p.returncode, 0, p.stdout)
        self.assertIn("started: c-2", p.stdout)

    def test_a_name_that_is_not_a_worker_is_refused_without_a_request(self):
        import tempfile
        d = tempfile.mkdtemp(prefix="rs-")
        self.addCleanup(lambda: __import__("shutil").rmtree(d, ignore_errors=True))
        with open(os.path.join(d, "workers"), "w") as f:
            f.write("a\nc\n")
        script = os.path.join(BENCH, "restart_member.py")
        for argv in (["zed"], ["../x"], []):
            p = subprocess.run(["python3", script] + argv, env=dict(os.environ, COORDBENCH_RESTART_DIR=d),
                               stdout=subprocess.PIPE, text=True)
            self.assertEqual(p.returncode, 2, p.stdout)
            self.assertIn("a, c", p.stdout)
        self.assertEqual(sorted(os.listdir(d)), ["workers"])


class TestSettings(unittest.TestCase):
    def test_the_scenario_files_allow_both_role_arms_with_role_settings(self):
        import scenario
        for name in ("s1", "s2", "s6"):
            s = scenario.load(name)
            self.assertIn("K3", s["arms"], name)
            self.assertIn("B1-roles", s["arms"], name)
            self.assertNotIn("B1-roles", s.get("arms_at_m0", []), name)
            cfg = s["roles"]
            self.assertEqual(cfg["arms"], ["K3", "B1-roles"])
            self.assertEqual(cfg["members"], ["integrator", "supervisor"])
            self.assertIn("model", cfg)
            self.assertGreater(cfg["per_role_usd"], 0)

    def test_settings_resolve_from_the_scenario_then_the_command_line(self):
        class A:
            roles = None
            roles_model = None
            role_usd = None
            roles_grace_s = None
            model = "agent-model"
            max_run_usd = 3.0
        scn = {"roles": {"arms": ["K3", "B1-roles"], "members": ["integrator", "supervisor"], "model": "role-model",
                         "per_role_usd": 0.25, "grace_s": 90, "max_restarts": 2}}
        cfg = roles.resolve(A(), scn, "K3", n_workers=4)
        self.assertEqual((cfg["members"], cfg["model"], cfg["per_role_usd"], cfg["grace_s"], cfg["max_restarts"]),
                         (["integrator", "supervisor"], "role-model", 0.25, 90, 2))
        a = A()
        a.roles, a.roles_model, a.role_usd, a.roles_grace_s = "integrator", "other", 0.5, 5
        cfg = roles.resolve(a, scn, "B1-roles", n_workers=4)
        self.assertEqual((cfg["members"], cfg["model"], cfg["per_role_usd"], cfg["grace_s"]), (["integrator"], "other", 0.5, 5))
        self.assertIsNone(roles.resolve(A(), scn, "K2", n_workers=4))
        self.assertIsNone(roles.resolve(A(), scn, "B1", n_workers=4))
        cfg = roles.resolve(A(), None, "K3", n_workers=2)  # a fixture with no scenario file: both roles, the agent model
        self.assertEqual((cfg["members"], cfg["model"]), (["integrator", "supervisor"], "agent-model"))
        self.assertAlmostEqual(cfg["per_role_usd"], 0.75)  # the run cap (3.0) spread over every member (2 workers, 2 roles)
        with self.assertRaises(ValueError):
            a.roles = "treasurer"
            roles.resolve(a, scn, "K3", n_workers=2)


class TestReportShowsRoles(unittest.TestCase):
    def test_the_report_has_the_roles_cost_beside_the_total(self):
        from helpers import make_record
        recs = []
        for i in range(3):
            r = make_record(arm="K3", run="r%02d" % i, cost=0.5)
            r["spend"].update(workers_usd=0.3, roles_usd=0.2)
            recs.append(r)
            recs.append(make_record(arm="K2", run="r%02d" % i, cost=0.3))
        a = report.analyse(recs, resamples=200)
        cell = a["scenarios"]["trivial"]["arms"]["K3"]
        self.assertAlmostEqual(cell["metrics"]["roles_cost_usd"]["median"], 0.2)
        self.assertAlmostEqual(cell["metrics"]["cost_usd"]["median"], 0.5)
        self.assertIsNone(a["scenarios"]["trivial"]["arms"]["K2"]["metrics"].get("roles_cost_usd"))
        self.assertIn("roles_cost_usd", report.render_markdown(a))


class TestSchema(unittest.TestCase):
    def test_the_roles_key_is_optional_but_checked_when_present(self):
        from helpers import make_record
        r = make_record(arm="K3")
        self.assertEqual(schema.validate_record(r), [])
        r["roles"] = {"model": None, "members": {"integrator": {"state": "ok"}}}
        self.assertTrue(schema.validate_record(r))  # a member needs its numbers
        r["roles"] = None
        self.assertEqual(schema.validate_record(r), [])
        r["roles"] = {"model": None, "members": {"integrator": {"turns": 1, "tokens": {}, "cost_usd": 0.1,
                                                                "wall_s": 1.0, "exit": 0, "state": "ok"}},
                      "replacements": {}, "restarts": []}
        self.assertEqual(schema.validate_record(r), [])
