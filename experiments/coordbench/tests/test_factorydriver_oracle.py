"""factorydriver.py against a frozen copy of itself from before the #1441 round 5 health refactor (tests/factorydriver_frozen.py):
`validate` on seeded configs, `plan` on seeded configs and directories (every step, as data), and `validate_record` on seeded
records must give identical results, errors in the same order. Nothing runs: `plan` only builds data, and no Docker, model or
network is involved."""
import copy
import random
import unittest

import helpers  # noqa: F401  (puts the bench directory on the import path)
import factorydriver as new
import factorydriver_frozen as old

SHA = "a" * 64


def pick(rng, options):
    return options[rng.randrange(len(options))]


def config(rng):
    cfg = new.default_config(pick(rng, ("O0", "OK", "OK1", "OK", "X9")))
    if rng.randrange(4) == 0:
        cfg["scenario"] = pick(rng, ("s2", "", None))
    cfg["model"] = pick(rng, ("m", "m", "", "  ", None))
    cfg["agent_cli_version"] = pick(rng, ("1.2", "1.2", "", None))
    cfg["ao"] = pick(rng, ({"commit": "c", "build": "dev"}, {"commit": "c", "build": "packaged"}, {"commit": "", "build": "dev"},
                           {"commit": "c", "build": "nightly"}, {}, None))
    cfg["workers"] = pick(rng, (4, 4, 1, 0, -2, "4", None, True))
    cfg["klatch_sha256"] = pick(rng, (SHA, SHA, "", "zz", "A" * 64, None))
    cfg["pool_size"] = pick(rng, (8, 8, 4, 5, "8", None))
    switches = dict(cfg["switches"])
    for _ in range(rng.randrange(3)):
        key = pick(rng, sorted(switches) or ["AO_X"])
        action = rng.randrange(3)
        if action == 0:
            switches.pop(key, None)
        elif action == 1:
            switches[key] = "on"
    cfg["switches"] = pick(rng, (switches, switches, switches, None, {}))
    cfg["egress_allow"] = pick(rng, (list(new.EGRESS_ALLOW), list(new.EGRESS_ALLOW), ["evil.example"], [], None,
                                      list(new.EGRESS_ALLOW) + ["x.example"]))
    cfg["paid"] = pick(rng, (False, True))
    cfg["image"] = pick(rng, (cfg["image"], "", None, "custom:1"))
    cfg["arm_texts"] = pick(rng, ({}, {}, {"orchestrator": "do it"}, {"orchestrator": ""}))
    return cfg


def steps_of(steps):
    return [vars(s) for s in steps]


class ValidateTests(unittest.TestCase):
    def test_validate_matches_on_seeded_configs(self):
        seen = set()
        for seed in range(4000):
            cfg = config(random.Random(seed))
            got, want = new.validate(copy.deepcopy(cfg)), old.validate(copy.deepcopy(cfg))
            self.assertEqual(got, want, (seed, cfg))
            seen.update(e.split(" ")[0] for e in got)
        self.assertIn("pool_size", seen)
        self.assertIn("klatch_sha256", seen)
        self.assertIn("workers", seen)
        self.assertIn("kill", seen)
        self.assertIn("egress", seen)
        self.assertIn("ao", seen)
        self.assertIn("model", seen)
        self.assertIn("arm", seen)
        self.assertIn("scenario", seen)

    def test_the_default_config_is_valid_for_every_arm_once_filled(self):
        for arm in new.ARMS:
            cfg = new.default_config(arm)
            cfg.update(model="m", agent_cli_version="1", klatch_sha256=SHA, ao={"commit": "c", "build": "dev"})
            self.assertEqual(new.validate(cfg), [], arm)
            self.assertEqual(old.validate(cfg), [], arm)


class PlanTests(unittest.TestCase):
    def test_plan_matches_on_seeded_configs(self):
        arms = set()
        for seed in range(1500):
            rng = random.Random(seed)
            cfg = config(rng)
            if cfg["arm"] not in new.ARMS:
                cfg["arm"] = "OK"
            if not isinstance(cfg.get("pool_size"), int):
                cfg["pool_size"] = 8
            run_dir = pick(rng, ("/r/run-1", "/r/run-2", "/tmp/x/run-%d" % seed))
            out_dir = pick(rng, ("/r/out", "/o/%d" % seed))
            try:
                want = steps_of(old.plan(copy.deepcopy(cfg), run_dir, out_dir))
            except Exception as e:
                with self.assertRaises(type(e)):
                    new.plan(copy.deepcopy(cfg), run_dir, out_dir)
                continue
            got = steps_of(new.plan(copy.deepcopy(cfg), run_dir, out_dir))
            self.assertEqual(got, want, (seed, cfg))
            arms.add((cfg["arm"], tuple(s["name"] for s in got)))
        names = {a for a, _ in arms}
        self.assertEqual(names, {"O0", "OK", "OK1"})
        self.assertEqual(len({n for _, n in arms}), 3, "O0, OK and OK1 differ in their steps")

    def test_the_step_order_is_pinned(self):
        cfg = new.default_config("OK")
        names = [s.name for s in new.plan(cfg, "/r/run", "/r/out")]
        self.assertEqual(names, ["network", "proxy", "pool-check", "container", "fixture", "hooks", "claude-state", "daemon",
                                 "project", "spawn", "reaper", "poll-checker", "teardown"])
        plain = [s.name for s in new.plan(new.default_config("O0"), "/r/run", "/r/out")]
        self.assertEqual(plain, ["network", "proxy", "container", "fixture", "claude-state", "daemon", "project", "spawn",
                                 "poll-checker", "teardown"])


class RecordTests(unittest.TestCase):
    def record(self, rng):
        cfg = new.default_config("OK")
        cfg.update(model="m", agent_cli_version="1", klatch_sha256=SHA, ao={"commit": "c", "build": "dev"})
        p, h = new.preregistration(cfg)
        rec = new.build_record(p, h, "run-1", False, "ok", 12.5, {"integration_ok": True}, [], [], ["n"])
        for key in rng.sample(sorted(rec), rng.randrange(0, 4)):
            del rec[key]
        if rng.randrange(3) == 0:
            rec["kind"] = pick(rng, ("pooled", "", None))
        if rng.randrange(3) == 0:
            rec["pooled"] = pick(rng, (True, None, 0))
        if rng.randrange(3) == 0:
            rec["preregistration_sha256"] = pick(rng, ("short", "G" * 64, None, ""))
        if rng.randrange(3) == 0:
            rec["outcome"] = pick(rng, ("nope", None, "timeout", "invalid"))
        if rng.randrange(2) == 0:
            rec["cost"] = pick(rng, ({"known": False, "usd": 1}, {"known": True}, {"known": True, "usd": 2.5},
                                     {"known": True, "usd": "x"}, {}, {"usd": 1}, None, {"known": False, "reason": "r"}))
        return rec

    def test_validate_record_matches_on_seeded_records(self):
        seen = set()
        for seed in range(4000):
            rec = self.record(random.Random(seed))
            got, want = new.validate_record(rec), old.validate_record(rec)
            self.assertEqual(got, want, (seed, rec))
            seen.update(got)
        for text in ("kind must be factory-local", "cost.known is required", "a known cost needs usd",
                     "cost is unknown, so no usd may be recorded", "preregistration_sha256 must be a sha256"):
            self.assertIn(text, seen)
        self.assertTrue(any(e.startswith("missing ") for e in seen))

    def test_build_record_is_unchanged(self):
        cfg = new.default_config("OK1")
        cfg.update(model="m", agent_cli_version="1", klatch_sha256=SHA, ao={"commit": "c", "build": "dev"})
        p, h = new.preregistration(cfg)
        args = (p, h, "run-9", True, "error", 3, {"c": 1}, ["h"], ["i"], ["n"], [{"s": 1}])
        self.assertEqual(new.build_record(*args), old.build_record(*args))
        self.assertEqual(new.preregistration(cfg), old.preregistration(cfg))


if __name__ == "__main__":
    unittest.main()
