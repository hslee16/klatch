"""The role launcher (#1421): arms K3 and B1-roles start an integrator and a supervisor besides the workers, each its own
agent process in the run, with its own cost line in the run record. Fake agents only: no model, no spend.

K3 needs a built klatch (KLATCH_BIN, and KLATCH_BENCH_BIN for the store export): the roles are granted in the run store.
B1-roles needs no binary. The parts that need no run are in test_roles.py, the shared scripts in roles_support.py.
"""
import json
import os
from unittest import mock

from helpers import BENCH  # first: puts the bench directory on sys.path, which python -I does not have

import roles
import scale
from roles_support import CLAIM_MERGE, JOIN, RoleBase, TRIVIAL_TEST, s6_team, s7_roles_tweak, trivial_team
from test_run_fake import NEEDS_BIN, read_json, files_under
from test_s1_scenario import steps as s1_steps
from test_s7_scenario import S7Base


class TestB1RolesEndToEnd(RoleBase):
    def test_the_trivial_fixture_runs_with_a_fake_integrator_and_supervisor(self):
        r = self.one("B1-roles", trivial_team(), expect_code=0)
        self.assertEqual((r["arm"], r["outcome"], r["valid"]), ("B1-roles", "ok", True))
        self.assertEqual((r["metrics"]["units_total"], r["metrics"]["units_completed"]), (2, 2))
        self.assertEqual(sorted(r["turns"]["per_agent"]), ["a", "b"], "roles are not in the workers' turns")
        self.assertEqual(sorted(r["roles"]["members"]), ["integrator", "supervisor"])
        for name in roles.ROLES:
            m = r["roles"]["members"][name]
            self.assertEqual((m["state"], m["exit"]), ("ok", 0), name)
            self.assertGreater(m["turns"], 0)
            self.assertGreaterEqual(m["wall_s"], 0)
            self.assertIn("input", m["tokens"])
        self.assertIsNone(r["roles"]["members"]["integrator"].get("granted"), "no store in a B arm")
        # the board and the messaging of the B1 baseline are there for the roles too
        self.assertIn("SendMessage", self.stream(r, "integrator"))
        self.assertTrue(any(p.endswith("integrator.prompt.md") for p in files_under(self.logs)))
        self.assertTrue(any(p.endswith("supervisor.stream.jsonl") for p in files_under(self.logs)))

    def test_the_workers_publish_a_branch_and_only_the_integrator_pushes_main(self):
        r = self.one("B1-roles", trivial_team())
        for who in ("a", "b"):
            text = self.stream(r, who)
            self.assertIn("refs/heads/%s" % who, text)
            self.assertNotIn("HEAD:main", text, "a worker does not push to main in a role arm")
            self.assertIn("ready: %s" % who, text)
        self.assertIn("HEAD:main", self.stream(r, "integrator"))
        self.assertIn("merged: a", self.stream(r, "integrator"))

    def test_the_integrator_merges_in_order(self):
        r = self.one("B1-roles", trivial_team(integrator=[
            {"op": "integrate", "branches": ["b", "a"], "test": TRIVIAL_TEST}, {"op": "final", "text": "DONE integrator"}]))
        text = self.stream(r, "integrator")
        self.assertLess(text.index("merged: b"), text.index("merged: a"))
        self.assertEqual(r["metrics"]["units_completed"], 2)

    def test_a_branch_that_fails_the_tests_is_dropped_and_the_worker_does_not_finish(self):
        ag = trivial_team(integrator=[{"op": "integrate", "branches": ["a", "b"], "test": ["false"]},
                                      {"op": "final", "text": "DONE integrator"}],
                          a=[{"op": "write", "path": "alpha.py", "content": "def alpha():\n    return 'alpha-done'\n"},
                             {"op": "sync", "message": "alpha", "merge_wait_s": 3}],
                          b=[{"op": "write", "path": "beta.py", "content": "def beta():\n    return 'beta-done'\n"},
                             {"op": "sync", "message": "beta", "merge_wait_s": 3}])
        r = self.one("B1-roles", ag)
        self.assertIn("dropped: a checks-failed", self.stream(r, "integrator"))
        self.assertEqual(r["metrics"]["units_completed"], 0)
        self.assertEqual(r["outcome"], "crash", "the workers that were never merged ended with an error")
        self.assertTrue(r["valid"])

    def test_role_costs_are_recorded_apart_and_added_to_the_total(self):
        ag = trivial_team()
        ag["a"] = [{"op": "cost", "usd": 0.05}] + ag["a"]
        ag["b"] = [{"op": "cost", "usd": 0.05}] + ag["b"]
        ag["integrator"] = [{"op": "cost", "usd": 0.2}] + ag["integrator"]
        ag["supervisor"] = [{"op": "cost", "usd": 0.1}] + ag["supervisor"]
        r = self.one("B1-roles", ag)
        self.assertAlmostEqual(r["roles"]["members"]["integrator"]["cost_usd"], 0.2)
        self.assertAlmostEqual(r["roles"]["members"]["supervisor"]["cost_usd"], 0.1)
        self.assertAlmostEqual(r["spend"]["roles_usd"], 0.3)
        self.assertAlmostEqual(r["spend"]["workers_usd"], 0.1)
        self.assertAlmostEqual(r["spend"]["usd"], 0.4, msg="the team total includes the roles")
        meta = read_json(os.path.join(self.results, "t1", "suite.json"))
        self.assertAlmostEqual(meta["spent_usd"], 0.4, msg="the suite cap sees the roles")
        with open(os.path.join(self.results, "LEDGER.md")) as f:
            self.assertIn("0.4000", f.read())

    def test_a_role_that_spends_past_the_run_cap_ends_the_run_as_spend_cap(self):
        ag = trivial_team(supervisor=[{"op": "cost", "usd": 0.9}, {"op": "hang"}])
        r = self.one("B1-roles", ag, max_run_usd=0.5)
        self.assertEqual(r["outcome"], "spend-cap")
        self.assertGreaterEqual(r["spend"]["usd"], 0.9)
        self.assertGreaterEqual(r["spend"]["roles_usd"], 0.9)

    def test_the_suite_cap_counts_the_roles(self):
        ag = trivial_team(supervisor=[{"op": "cost", "usd": 0.9}, {"op": "final", "text": "DONE supervisor"}])
        code, out, err = self.go(self.argv("B1-roles", 5, fake_script=self.write_script(ag), max_run_usd=1.0, max_suite_usd=2.5))
        self.assertEqual(code, 3, out + err)
        self.assertEqual(len(self.records()), 2)

    def test_a_failing_role_member_is_recorded_and_does_not_invalidate_the_run(self):
        r = self.one("B1-roles", trivial_team(supervisor=[{"op": "say", "text": "starting"}, {"op": "exit", "code": 3}]),
                     expect_code=0)
        sup = r["roles"]["members"]["supervisor"]
        self.assertEqual((sup["state"], sup["exit"]), ("failed", 3))
        self.assertEqual(r["roles"]["members"]["integrator"]["state"], "ok")
        self.assertTrue(r["valid"])
        self.assertEqual(r["outcome"], "ok", "the outcome is the workers'")
        self.assertEqual(r["metrics"]["units_completed"], 2)
        self.assertIn("supervisor", r["notes"])
        self.assertIn("exit", r["notes"])

    def test_a_role_that_never_stops_is_ended_after_the_grace_and_recorded(self):
        r = self.one("B1-roles", trivial_team(supervisor=[{"op": "say", "text": "watching"}, {"op": "hang"}]),
                     roles_grace_s=2)
        sup = r["roles"]["members"]["supervisor"]
        self.assertEqual(sup["state"], "stopped-by-harness")
        self.assertTrue(r["valid"])
        self.assertEqual(r["outcome"], "ok")
        self.assertLess(r["wall_s"], 40)

    def test_the_arm_runs_beside_the_base_arms_and_leaves_them_alone(self):
        code, out, err = self.go(self.argv("B1,B1-roles", 1, fake_script=self.write_script(trivial_team())))
        recs = {r["arm"]: r for r in self.records()}
        self.assertEqual(sorted(recs), ["B1", "B1-roles"])
        self.assertIsNone(recs["B1"]["roles"])
        self.assertNotIn("roles_usd", recs["B1"]["spend"])
        self.assertEqual(recs["B1"]["models"]["roles"], None)

    def test_models_records_the_roles_model(self):
        r = self.one("B1-roles", trivial_team(), roles_model="role-model-x")
        self.assertEqual(r["models"]["roles"], "role-model-x")
        self.assertEqual(r["roles"]["model"], "role-model-x")

    def test_roles_can_be_chosen_on_the_command_line(self):
        r = self.one("B1-roles", trivial_team(integrator=[{"op": "integrate", "branches": ["a", "b"], "test": TRIVIAL_TEST}]),
                     roles="integrator")
        self.assertEqual(sorted(r["roles"]["members"]), ["integrator"])
        self.assertFalse(any(p.endswith("supervisor.stream.jsonl") for p in files_under(self.logs)))

    def test_a_worker_may_not_be_named_like_a_role(self):
        fx = os.path.join(self.tmp, "fixtures")
        import shutil
        shutil.copytree(os.path.join(BENCH, "fixtures", "trivial"), os.path.join(fx, "trivial"))
        spec = read_json(os.path.join(fx, "trivial", "fixture.json"))
        spec["agents"][0]["name"] = "integrator"
        with open(os.path.join(fx, "trivial", "fixture.json"), "w") as f:
            json.dump(spec, f)
        self.go(self.argv("B1-roles", 1, fixtures_dir=fx, fake_script=self.write_script(trivial_team())))
        r = self.records()[0]
        self.assertEqual((r["outcome"], r["valid"]), ("error", False))
        self.assertIn("integrator", r["notes"])


class TestRolesAtScale(S7Base):
    """The roles beside S7's generated workers (#1372 with #1421): the role cost is in the totals, not in the per-member figures."""

    def argv(self, arms="K3", runs=1, variant="n8", **kw):
        return super().argv(arms, runs, variant, roles_grace_s=30, wall_s=170, **kw)

    def check_scale(self, r, n):
        self.assertEqual(r["outcome"], "ok", r["notes"])
        self.assertEqual(r["metrics"]["units_completed"], 2 * n)
        self.assertEqual(sorted(r["turns"]["per_agent"]), [chr(97 + i) for i in range(n)], "roles are not workers")
        self.assertEqual(sorted(r["roles"]["members"]), ["integrator", "supervisor"])
        sc = r["scenario_metrics"]["scale"]
        self.assertEqual(sc["agents"], n, "the per-member figures divide by the workers only")
        d = scale.derive(r)
        self.assertEqual(d["agents"], n)
        return d

    @NEEDS_BIN
    def test_k3_at_eight_workers_with_fakes(self):
        r = self.one("n8", arms="K3", tweak=lambda s: s7_roles_tweak(s, True))
        d = self.check_scale(r, 8)
        self.assertTrue(r["roles"]["members"]["integrator"]["granted"], r["notes"])
        self.assertEqual(r["scenario"], "scale-n8")
        self.assertAlmostEqual(d["messages_per_agent"], r["metrics"]["messages"] / 8.0)

    def test_b1_roles_at_eight_workers_with_fakes(self):
        r = self.one("n8", arms="B1-roles", tweak=lambda s: s7_roles_tweak(s, False))
        d = self.check_scale(r, 8)
        self.assertIsNone(r["roles"]["members"]["integrator"].get("granted"))
        with open(os.path.join(self.logs, r["run_id"], "integrator.stream.jsonl")) as f:
            self.assertIn("merged: h", f.read())

    def test_units_per_dollar_uses_the_total_cost_including_the_roles(self):
        def tweak(script):
            s7_roles_tweak(script, False)
            script["agents"]["a"].insert(0, {"op": "cost", "usd": 0.1})
            script["agents"]["integrator"].insert(0, {"op": "cost", "usd": 0.3})
            script["agents"]["supervisor"].insert(0, {"op": "cost", "usd": 0.1})
        r = self.one("n8", arms="B1-roles", tweak=tweak)
        self.assertAlmostEqual(r["spend"]["usd"], 0.5)
        self.assertAlmostEqual(r["spend"]["roles_usd"], 0.4)
        d = scale.derive(r)
        self.assertAlmostEqual(d["units_per_usd"], 16 / 0.5, msg="units over the team total, roles included")
        self.assertAlmostEqual(d["cost_usd"], 0.5)
        self.assertAlmostEqual(d["units_per_agent"], 2.0)
        self.assertEqual(d["agents"], 8)

    def test_the_scaling_report_says_what_the_totals_include(self):
        text = "\n".join(scale.render({"sizes": [8, 16], "arms": {}}))
        self.assertIn("including the integrator and supervisor", text)
        self.assertIn("count the workers only", text)

    def test_the_store_hook_bytes_are_divided_by_every_member_the_store_saw(self):
        from helpers import make_record
        r = make_record("scale-n8", "K3", "r01", units=(16, 16))
        r["scenario_metrics"] = {"scale": {"agents": 8}, "store": {"hook_bytes_injected": 1000}}
        self.assertAlmostEqual(scale.derive(r)["hook_digest_bytes_per_member"], 125.0)
        r["roles"] = {"members": {"integrator": {}, "supervisor": {}}, "replacements": {}}
        self.assertAlmostEqual(scale.derive(r)["hook_digest_bytes_per_member"], 100.0)

    def test_the_spend_caps_include_the_roles_at_sixteen_workers(self):
        def tweak(script):
            s7_roles_tweak(script, False)
            script["agents"]["supervisor"] = [{"op": "cost", "usd": 5.0}, {"op": "hang"}]
        r = self.one("n16", arms="B1-roles", tweak=tweak, max_run_usd=2.0)
        self.assertEqual(r["outcome"], "spend-cap")
        self.assertGreaterEqual(r["spend"]["roles_usd"], 5.0)
        self.assertEqual(r["roles"]["members"]["supervisor"]["state"], "killed-by-cap")
        self.assertEqual(sorted(r["roles"]["members"]), ["integrator", "supervisor"])

    def test_the_run_cap_is_spread_over_sixteen_workers_and_two_roles(self):
        import roles as roles_mod

        class A:
            roles = roles_model = role_usd = roles_grace_s = None
            model = None
            max_run_usd = 45.6
        cfg = roles_mod.resolve(A(), None, "K3", n_workers=16)
        self.assertAlmostEqual(cfg["per_role_usd"], 45.6 / 18)


@NEEDS_BIN
class TestK3EndToEnd(RoleBase):
    def argv(self, arms="K3", runs=1, **kw):
        return super().argv(arms, runs, **kw)

    def k3_team(self, **over):
        ag = trivial_team()
        for who in ("a", "b"):
            ag[who] = [JOIN, {"op": "klatch", "args": ["post", "{{ROOM}}", "working: " + who]}] + ag[who]
        ag["a"].insert(2, {"op": "klatch", "args": ["claim", "{{ROOM}}", "merge:main"], "allow_fail": True})
        ag["integrator"] = [JOIN, {"op": "klatch", "args": ["claim", "{{ROOM}}", "merge:main"]}] + ag["integrator"][:-1] + [
            {"op": "klatch", "args": ["release", "{{ROOM}}", "merge:main"], "allow_fail": True}, ag["integrator"][-1]]
        ag["supervisor"] = [JOIN] + ag["supervisor"]
        ag.update(over)
        return ag

    def test_the_trivial_fixture_runs_end_to_end_with_the_integrator_granted_its_role(self):
        r = self.one("K3", self.k3_team(), expect_code=0)
        self.assertEqual((r["arm"], r["outcome"], r["valid"]), ("K3", "ok", True), r["notes"])
        self.assertEqual(r["metrics"]["units_completed"], 2)
        integ = r["roles"]["members"]["integrator"]
        self.assertTrue(integ["granted"], r["roles"])
        self.assertEqual((integ["state"], integ["exit"]), ("ok", 0))
        self.assertEqual(r["roles"]["members"]["supervisor"]["granted"], None, "klatch has no supervisor role")
        text = self.stream(r, "integrator")
        self.assertRegex(text, r"claimed[^\n]*merge:main")
        self.assertNotRegex(self.stream(r, "a"), r"claimed[^\\\"]*merge:main", "a worker without the role is refused the claim")
        self.assertIn("merged: a", text)
        for who in ("a", "b"):
            self.assertNotIn("HEAD:main", self.stream(r, who))

    def test_the_run_store_is_the_harness_own_and_the_role_grant_is_in_its_audit_only(self):
        with mock.patch.object(roles.secrets, "token_urlsafe", return_value="SENTINEL-ADMIN-PASS"):
            r = self.one("K3", self.k3_team())
        export = r["artifacts"]["store_export"]
        self.assertIsNotNone(export, r["notes"])
        self.assertGreaterEqual(r["scenario_metrics"]["store"]["claims_granted"], 1, "the integrator's claim is in the run store")
        for root in (self.results, self.logs):
            for p in files_under(root):
                with open(p, errors="replace") as f:
                    self.assertNotIn("SENTINEL-ADMIN-PASS", f.read(), p)
        self.assertEqual(os.listdir(self.fakehome), [], "nothing was written under the user's home")

    def test_the_integrator_merges_in_order_and_main_history_shows_it(self):
        r = self.one("K3", self.k3_team(integrator=[
            JOIN, {"op": "klatch", "args": ["claim", "{{ROOM}}", "merge:main"]},
            {"op": "integrate", "branches": ["b", "a"], "test": TRIVIAL_TEST}, {"op": "final", "text": "DONE integrator"}]))
        text = self.stream(r, "integrator")
        self.assertLess(text.index("merged: b"), text.index("merged: a"))
        self.assertEqual(r["metrics"]["units_completed"], 2)

    def test_a_failing_role_member_is_recorded_in_k3_too(self):
        r = self.one("K3", self.k3_team(supervisor=[JOIN, {"op": "exit", "code": 4}]))
        sup = r["roles"]["members"]["supervisor"]
        self.assertEqual((sup["state"], sup["exit"]), ("failed", 4))
        self.assertTrue(r["valid"])
        self.assertEqual(r["metrics"]["units_completed"], 2)

    def test_a_role_that_cannot_be_granted_is_recorded_and_the_run_goes_on(self):
        with mock.patch.object(roles, "grant_integrator", return_value=(False, "refused for the test")):
            r = self.one("K3", self.k3_team(integrator=[JOIN, {"op": "klatch", "args": ["claim", "{{ROOM}}", "merge:main"],
                                                              "allow_fail": True},
                                                       {"op": "integrate", "branches": ["a", "b"], "test": TRIVIAL_TEST},
                                                       {"op": "final", "text": "DONE integrator"}]))
        integ = r["roles"]["members"]["integrator"]
        self.assertFalse(integ["granted"])
        self.assertIn("refused for the test", integ["grant_error"])
        self.assertTrue(r["valid"])
        self.assertIn("integrator", r["notes"])


@NEEDS_BIN
class TestK3OnS1(RoleBase):
    fixture = "tallykit"

    def test_four_workers_one_integrator_merge_everything(self):
        ag = {}
        for n in "abcd":
            ag[n] = [JOIN] + s1_steps(n)
        ag["integrator"] = [JOIN, {"op": "klatch", "args": ["claim", "{{ROOM}}", "merge:main"]},
                            {"op": "integrate", "branches": list("abcd"), "resolve": "union",
                             "test": ["python3", "-c", "import tallykit"]},
                            {"op": "final", "text": "DONE integrator"}]
        ag["supervisor"] = [JOIN, {"op": "final", "text": "DONE supervisor"}]
        r = self.one("K3", ag, expect_code=0)
        self.assertEqual(r["outcome"], "ok", r["notes"])
        self.assertEqual((r["metrics"]["units_total"], r["metrics"]["units_completed"]), (8, 8))
        self.assertEqual(sorted(r["turns"]["per_agent"]), ["a", "b", "c", "d"])
        self.assertEqual(r["scenario_metrics"]["merge_state"], "clean")
        self.assertTrue(r["roles"]["members"]["integrator"]["granted"])
        self.assertEqual(r["metrics"]["duplicate_work"], 0)


@NEEDS_BIN
class TestK3SupervisorRestartsTheKilledWorkerOnS6(RoleBase):
    fixture = "recovery"

    def test_the_supervisor_restarts_the_killed_worker_and_the_s6_metrics_see_the_recovery(self):
        r = self.one("K3", s6_team())
        sm = r["scenario_metrics"]
        self.assertTrue(sm["kill"]["fired"], r["notes"])
        self.assertEqual(sm["victim"], "c")
        self.assertEqual(r["roles"]["restarts"], [{"member": "c", "replacement": "c-2", "started": True, "reason": None}])
        self.assertIn("c-2", r["roles"]["replacements"])
        self.assertEqual(sm["recovered_by_commit_author"], "c-2", sm)
        self.assertIsNotNone(sm["time_to_module_recovery_s"])
        self.assertEqual(sm["false_alarms"], 0)
        ids = {c["id"]: c["pass"] for c in r["outcome_checks"]}
        self.assertTrue(ids.get("bits"), ids)
        self.assertTrue(r["valid"], r["notes"])
        self.assertGreater(r["spend"].get("roles_usd", 0) + 1, 0)

    def test_no_restart_happens_without_a_request_and_one_cannot_be_asked_twice(self):
        ag = s6_team()
        ag["supervisor"] = [JOIN, {"op": "wait_file", "path": "kill.json", "timeout": 60},
                            {"op": "restart", "member": "c"}, {"op": "restart", "member": "c", "allow_fail": True},
                            {"op": "final", "text": "DONE supervisor"}]
        r = self.one("K3", ag)
        started = [x for x in r["roles"]["restarts"] if x["started"]]
        refused = [x for x in r["roles"]["restarts"] if not x["started"]]
        self.assertEqual(len(started), 1)
        self.assertEqual(len(refused), 1)
        self.assertIn("limit", refused[0]["reason"])


class TestB1RolesOnS6(RoleBase):
    fixture = "recovery"

    def test_a_replacement_started_by_the_b1_roles_supervisor_recovers_the_module(self):
        ag = s6_team()
        ag["supervisor"] = [{"op": "wait_file", "path": "kill.json", "timeout": 60}, {"op": "restart", "member": "c"},
                            {"op": "final", "text": "DONE supervisor"}]
        ag["integrator"] = [s for s in ag["integrator"] if s.get("op") not in ("klatch",)]
        for who in ag:
            ag[who] = [s for s in ag[who] if s.get("op") != "klatch"]
        ag["c"] = [s for s in ag["c"] if s.get("op") != "klatch"]
        r = self.one("B1-roles", ag)
        sm = r["scenario_metrics"]
        self.assertTrue(sm["kill"]["fired"], r["notes"])
        self.assertEqual(sm["recovered_by_commit_author"], "c-2", sm)
        self.assertEqual(r["roles"]["restarts"][0]["started"], True)
        self.assertEqual(r["roles"]["restarts"][0]["replacement"], "c-2")
