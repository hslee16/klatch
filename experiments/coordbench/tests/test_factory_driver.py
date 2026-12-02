"""The F-local factory driver (#1937; SPEC section 14): plan, pre-registration, guards, record and a container-free dry run.

No docker, no model, no key, no network: the plan is only built, never executed, and the dry run drives a fake AO and the
fixture's own reference solution through the real hidden checker."""
import hashlib
import json
import os
import shutil
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import factorydriver as fd

SHA = "ab" * 32


def cfg(arm="OK", **kw):
    c = fd.default_config(arm)
    c.update(ao={"commit": "d1222682", "build": "dev"}, agent_cli_version="2.1.334", klatch_sha256=SHA,
             workers=4, pool_size=8, model="claude-sonnet-5-5")
    c.update(kw)
    return c


class Validate(unittest.TestCase):
    def test_a_complete_config_has_no_errors_for_every_arm(self):
        for arm in ("O0", "OK", "OK1"):
            self.assertEqual(fd.validate(cfg(arm)), [], arm)

    def test_an_unknown_arm_or_scenario_is_an_error(self):
        self.assertTrue(fd.validate(cfg("K2")))
        self.assertTrue(fd.validate(cfg(scenario="s9")))

    def test_the_pre_registration_fields_are_required(self):
        for key in ("model", "agent_cli_version"):
            c = cfg()
            c[key] = ""
            self.assertTrue(any(key in e for e in fd.validate(c)), key)
        c = cfg()
        c["ao"] = {"commit": "", "build": "dev"}
        self.assertTrue(any("commit" in e for e in fd.validate(c)))
        c = cfg()
        c["ao"] = {"commit": "d1222682", "build": "somehow"}
        self.assertTrue(any("build" in e for e in fd.validate(c)))

    def test_klatch_arms_need_the_binary_hash_and_o0_does_not(self):
        c = cfg("OK")
        c["klatch_sha256"] = ""
        self.assertTrue(any("sha256" in e for e in fd.validate(c)))
        c = cfg("O0")
        c["klatch_sha256"] = ""
        self.assertEqual(fd.validate(c), [])

    def test_the_pool_must_hold_more_bundles_than_workers(self):
        self.assertTrue(any("pool" in e for e in fd.validate(cfg(workers=4, pool_size=4))))
        self.assertEqual(fd.validate(cfg("O0", workers=4, pool_size=0)), [])

    def test_every_kill_switch_must_be_present_and_off(self):
        for name in fd.REQUIRED_SWITCHES:
            c = cfg()
            del c["switches"][name]
            self.assertTrue(any(name in e for e in fd.validate(c)), name)
        c = cfg()
        c["switches"]["AO_TELEMETRY_REMOTE"] = "on"
        self.assertTrue(any("AO_TELEMETRY_REMOTE" in e for e in fd.validate(c)))

    def test_egress_may_only_list_the_two_approved_hosts(self):
        self.assertEqual(fd.EGRESS_ALLOW, ("api.anthropic.com", "platform.claude.com"))
        self.assertTrue(any("egress" in e for e in fd.validate(cfg(egress_allow=["api.anthropic.com", "example.com"]))))


class Prereg(unittest.TestCase):
    def test_the_hash_is_stable_and_changes_with_any_registered_field(self):
        a, ha = fd.preregistration(cfg())
        b, hb = fd.preregistration(cfg())
        self.assertEqual(ha, hb)
        self.assertEqual(len(ha), 64)
        for change in ({"model": "claude-haiku-5-5"}, {"agent_cli_version": "2.1.335"}, {"klatch_sha256": "cd" * 32},
                       {"ao": {"commit": "e0000000", "build": "dev"}}, {"pool_size": 9}, {"arm": "OK1"}):
            self.assertNotEqual(fd.preregistration(cfg(**change))[1], ha, change)

    def test_it_records_what_section_14_6_lists_and_the_cost_method(self):
        p, _ = fd.preregistration(cfg(arm_texts={"orchestrator": "build four tickets"}))
        for key in ("arm", "scenario", "fixture", "n", "model", "ao", "agent_cli_version", "klatch_sha256", "switches",
                    "egress_allow", "identity_method", "pool_size", "arm_text_sha256", "cost_method", "primary_metric"):
            self.assertIn(key, p)
        self.assertEqual(p["arm_text_sha256"]["orchestrator"], hashlib.sha256(b"build four tickets").hexdigest())
        self.assertIn("unknown", p["cost_method"])
        self.assertEqual(p["primary_metric"], "integration_ok")


class Paths(unittest.TestCase):
    def setUp(self):
        self.root = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root, True)

    def test_a_run_directory_inside_the_temp_root_is_accepted(self):
        d = os.path.join(self.root, "run")
        os.makedirs(d)
        fd.check_run_dir(d, self.root)

    def test_users_and_homes_and_outsiders_are_refused(self):
        for bad in ("/Users/someone/run", os.path.expanduser("~/run"), tempfile.gettempdir() + "/outside-run-dir"):
            with self.assertRaises(fd.Refused):
                fd.check_run_dir(bad, self.root)

    def test_a_symlink_out_of_the_root_is_followed(self):
        outside = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, outside, True)
        link = os.path.join(self.root, "l")
        os.symlink(outside, link)
        with self.assertRaises(fd.Refused):
            fd.check_run_dir(link, self.root)


class Plan(unittest.TestCase):
    def names(self, arm):
        return [s.name for s in fd.plan(cfg(arm), "/run/x", "/run/x/out")]

    def container(self, arm="OK", **kw):
        return next(s for s in fd.plan(cfg(arm, **kw), "/run/x", "/run/x/out") if s.name == "container")

    def test_the_steps_are_in_order_and_the_daemon_starts_after_the_container(self):
        n = self.names("OK")
        self.assertEqual(n, ["network", "proxy", "pool-check", "container", "fixture", "hooks", "claude-state", "daemon",
                             "project", "spawn", "reaper", "poll-checker", "teardown"])
        self.assertLess(n.index("container"), n.index("daemon"))

    def test_arms_differ_exactly_where_klatch_comes_in(self):
        self.assertEqual(set(self.names("OK")) - set(self.names("OK1")), {"hooks"})
        gone = set(self.names("OK")) - set(self.names("O0"))
        self.assertEqual(gone, {"pool-check", "hooks", "reaper"})

    def test_the_container_has_init_an_internal_network_and_the_switches_before_the_daemon(self):
        s = self.container()
        a = s.argv
        self.assertIn("--init", a)
        self.assertEqual(a[a.index("--network") + 1], fd.network_name(cfg(), "/run/x"))
        env = dict(x.split("=", 1) for x in s.env_args if "=" in x)
        for name, value in fd.REQUIRED_SWITCHES.items():
            self.assertEqual(env.get(name, "<unset>"), value, name)
        self.assertEqual(env["HTTPS_PROXY"], "http://%s:8888" % fd.proxy_name(cfg(), "/run/x"))
        self.assertTrue(env["PATH"].startswith("/opt/smoke/wrap:"), "the wrapper is first on the PATH")

    def test_the_network_is_internal_and_the_proxy_allows_only_the_two_hosts(self):
        steps = {s.name: s for s in fd.plan(cfg(), "/run/x", "/run/x/out")}
        self.assertIn("--internal", steps["network"].argv)
        allow = steps["proxy"].files["allow"]
        self.assertEqual(allow.splitlines(), [r"^api\.anthropic\.com$", r"^platform\.claude\.com$"])

    def test_no_host_mount_except_the_output_directory_and_no_key_directory_in_the_environment(self):
        for arm in ("O0", "OK", "OK1"):
            s = self.container(arm)
            vols = [s.argv[i + 1] for i, x in enumerate(s.argv) if x == "-v"]
            hosts = [v.split(":")[0] for v in vols if v.startswith("/")]
            self.assertEqual(hosts, ["/run/x/out"], arm)
            self.assertNotIn("KLATCH_KEY_DIR", " ".join(s.env_args), arm)

    def test_the_key_is_passed_by_name_only_and_only_for_a_paid_run(self):
        self.assertNotIn("ANTHROPIC_API_KEY", self.container().env_args)
        s = self.container(paid=True)
        self.assertIn("ANTHROPIC_API_KEY", s.env_args)
        self.assertFalse([x for x in s.env_args if x.startswith("ANTHROPIC_API_KEY=")])

    def test_o0_has_no_klatch_anywhere(self):
        text = json.dumps([[s.argv, s.env_args] for s in fd.plan(cfg("O0"), "/run/x", "/run/x/out")]).lower()
        for word in ("klatch", "pool", "wrap"):
            self.assertNotIn(word, text.replace("klatch-ao-smoke", ""), word)

    def test_only_the_reaper_gets_the_key_directory(self):
        steps = fd.plan(cfg(), "/run/x", "/run/x/out")
        holders = [s.name for s in steps if "KLATCH_KEY_DIR" in " ".join(s.argv + s.env_args)]
        self.assertEqual(holders, ["reaper"])

    def test_the_image_must_provide_what_the_run_found_missing(self):
        for need in ("git", "tmux", "python3", "procps"):
            self.assertIn(need, fd.IMAGE_REQUIRES)


class Record(unittest.TestCase):
    def good(self):
        p, h = fd.preregistration(cfg())
        return fd.build_record(p, h, run_id="r1", dry_run=True, outcome="ok", wall_s=1.0,
                               checker={"units_completed": 8, "units_total": 8, "integration_ok": True},
                               egress_seen=[], interventions=[], notes=[])

    def test_a_good_record_validates(self):
        self.assertEqual(fd.validate_record(self.good()), [])

    def test_a_factory_record_is_never_pooled_and_cost_is_unknown(self):
        r = self.good()
        self.assertFalse(r["pooled"])
        self.assertEqual(r["cost"]["known"], False)
        r["pooled"] = True
        self.assertTrue(fd.validate_record(r))
        r = self.good()
        r["cost"] = {"known": False, "usd": 1.0}
        self.assertTrue(fd.validate_record(r))
        r["cost"] = {"known": True}
        self.assertTrue(fd.validate_record(r))

    def test_a_missing_preregistration_hash_is_an_error(self):
        r = self.good()
        r["preregistration_sha256"] = ""
        self.assertTrue(fd.validate_record(r))


class DryRun(unittest.TestCase):
    def setUp(self):
        self.root = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root, True)

    def run_dry(self, arm):
        d = os.path.join(self.root, arm)
        return fd.run_dry(cfg(arm), d, self.root), d

    def test_an_ok_run_completes_s1_with_the_real_checker_and_releases_claims_through_the_reaper(self):
        rec, d = self.run_dry("OK")
        self.assertEqual(rec["outcome"], "ok", rec["notes"])
        self.assertTrue(rec["dry_run"])
        self.assertTrue(rec["checker"]["integration_ok"], rec["checker"])
        self.assertEqual(rec["checker"]["units_completed"], rec["checker"]["units_total"])
        self.assertEqual(fd.validate_record(rec), [])
        steps = [s["name"] for s in rec["steps"]]
        self.assertEqual(steps, [s.name for s in fd.plan(cfg("OK"), d, os.path.join(d, "out"))])
        self.assertTrue(all(s["executed"] is False for s in rec["steps"] if s["name"] in ("network", "proxy", "container")))
        log = [json.loads(l) for l in open(os.path.join(d, "reaper.log")).read().splitlines()]
        finished = [i for l in log for i in l["finished"]]
        self.assertEqual(len(finished), 4, "four workers finished and were reaped")
        self.assertEqual(len(os.listdir(os.path.join(d, "done"))), 4)

    def test_an_o0_run_has_no_reaper_and_no_klatch_files(self):
        rec, d = self.run_dry("O0")
        self.assertEqual(rec["outcome"], "ok", rec["notes"])
        self.assertFalse(os.path.exists(os.path.join(d, "reaper.log")))
        self.assertNotIn("reaper", [s["name"] for s in rec["steps"]])

    def test_the_record_is_written_to_the_run_directory_and_matches_the_preregistration(self):
        rec, d = self.run_dry("OK")
        on_disk = json.load(open(os.path.join(d, "record.json")))
        self.assertEqual(on_disk["preregistration_sha256"], fd.preregistration(cfg("OK"))[1])
        self.assertEqual(on_disk, json.loads(json.dumps(rec)))

    def test_a_config_with_errors_or_a_bad_directory_runs_nothing(self):
        with self.assertRaises(fd.Refused):
            fd.run_dry(cfg("OK", pool_size=1), os.path.join(self.root, "x"), self.root)
        with self.assertRaises(fd.Refused):
            fd.run_dry(cfg("OK"), "/Users/someone/run", self.root)
        self.assertEqual(os.listdir(self.root), [])


class Cli(unittest.TestCase):
    def setUp(self):
        self.root = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.root, True)

    def test_dry_run_exits_zero_and_prints_the_record_path(self):
        out = []
        code = fd.main(["--arm", "O0", "--run-dir", os.path.join(self.root, "r"), "--root", self.root, "--dry-run",
                        "--ao-commit", "d1222682", "--ao-build", "dev", "--agent-cli-version", "2.1.334",
                        "--model", "claude-sonnet-5-5"], out=out.append)
        self.assertEqual(code, 0, out)
        self.assertTrue(os.path.exists(os.path.join(self.root, "r", "record.json")))

    def test_a_real_run_without_an_approval_file_is_refused(self):
        out = []
        code = fd.main(["--arm", "O0", "--run-dir", os.path.join(self.root, "r"), "--root", self.root, "--real",
                        "--ao-commit", "d1222682", "--ao-build", "dev", "--agent-cli-version", "2.1.334",
                        "--model", "claude-sonnet-5-5"], out=out.append)
        self.assertEqual(code, 2)
        self.assertIn("approval", " ".join(out))
        self.assertFalse(os.path.exists(os.path.join(self.root, "r")))

    def test_a_real_run_with_a_valid_approval_is_still_not_built(self):
        approval = os.path.join(self.root, "approval.json")
        with open(approval, "w") as f:
            json.dump({"approved_by": "owner", "approved_on": "2026-12-01", "suite_budget_usd": 5, "per_run_cap_usd": 2,
                       "scope": "factory smoke pilot", "models": ["claude-sonnet-5-5"], "expires_on": "2099-01-01"}, f)
        out = []
        code = fd.main(["--arm", "O0", "--run-dir", os.path.join(self.root, "r"), "--root", self.root, "--real",
                        "--budget-approved-in", approval, "--ao-commit", "d1222682", "--ao-build", "dev",
                        "--agent-cli-version", "2.1.334", "--model", "claude-sonnet-5-5"], out=out.append)
        self.assertEqual(code, 3)
        self.assertIn("owner", " ".join(out))


if __name__ == "__main__":
    unittest.main()
