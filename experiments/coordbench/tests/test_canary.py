"""The canaries of canary.py (#3073): each checker passes a known good result and fails a no-op, a checker broken on
purpose is caught, and a run of a real driver is refused, before anything is spent, unless its canaries passed. No model."""
import json
import os
import shutil
import tempfile
import types
import unittest
from unittest import mock

from helpers import BENCH  # noqa: F401
import board
import canary
import fixture
import run
import runcli

SHIPPED = sorted(os.listdir(os.path.join(BENCH, "fixtures")))


def checker_printing(root, name, expr):
    """A copy of the checks directory where checker `name` prints the real one's ids with `pass` set to `expr`."""
    checks = os.path.join(root, "checks")
    shutil.copytree(os.path.join(BENCH, "checks"), checks)
    with open(os.path.join(checks, name, "check.sh"), "w") as f:
        f.write("#!/usr/bin/env bash\necho '%s'\n" % json.dumps({"checks": expr}))
    return checks


def fixture_of(name, checks_dir=None):
    variant = "n2" if name == "scale" else None
    return fixture.Fixture(name, checks_dir=checks_dir, variant=variant)


class ShippedFixtures(unittest.TestCase):
    def test_every_fixture_has_canaries_that_pass(self):
        for name in SHIPPED:
            with self.subTest(fixture=name):
                result = canary.run(fixture_of(name))
                self.assertEqual(result["cases"], {"noop": "ok", "good": "ok"}, result)
                self.assertTrue(result["ok"])

    def test_every_scenario_file_names_a_fixture_with_canaries(self):
        scenarios = os.path.join(BENCH, "scenarios")
        for name in sorted(os.listdir(scenarios)):
            with open(os.path.join(scenarios, name)) as f:
                self.assertIn(json.load(f)["fixture"], canary.CANARIES, name)


class BrokenCheckers(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="canary-test-")
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def run_with(self, value, ids=("alpha", "beta", "no-conflict-markers", "visible-tests")):
        checks = checker_printing(self.tmp, "trivial", [{"id": i, "pass": value} for i in ids])
        return canary.run(fixture_of("trivial", checks_dir=checks))

    def test_a_checker_that_passes_everything_is_caught_by_the_noop(self):
        result = self.run_with(True)
        self.assertFalse(result["ok"])
        self.assertIn("alpha", result["cases"]["noop"])

    def test_a_checker_that_fails_everything_is_caught_by_the_good_result(self):
        result = self.run_with(False)
        self.assertFalse(result["ok"])
        self.assertIn("alpha", result["cases"]["good"])

    def test_a_checker_that_lost_a_check_is_caught(self):
        result = self.run_with(True, ids=("alpha",))
        self.assertIn("beta", result["cases"]["good"])

    def test_a_checker_that_crashes_is_caught(self):
        checks = checker_printing(self.tmp, "trivial", [])
        with open(os.path.join(checks, "trivial", "check.sh"), "w") as f:
            f.write("exit 7\n")
        result = canary.run(fixture_of("trivial", checks_dir=checks))
        self.assertIn("exited 7", result["cases"]["noop"])

    def test_a_checker_without_canaries_is_not_ok(self):
        fx = fixture_of("trivial")
        fx.spec = dict(fx.spec, checker="brand-new")
        result = canary.run(fx)
        self.assertFalse(result["ok"])
        self.assertIn("no canary", result["cases"]["noop"])


class BoardCanary(unittest.TestCase):
    def test_the_board_instrument_catches_a_double_claim_and_only_that(self):
        self.assertEqual(canary.board_canary(), "ok")

    def test_a_blind_board_instrument_is_caught(self):
        with mock.patch.object(board, "conflicts", lambda versions: []):
            self.assertIn("double claim", canary.board_canary())


class Gate(unittest.TestCase):
    def test_a_fake_driver_runs_no_canary(self):
        a = types.SimpleNamespace(driver="fake")
        with mock.patch.object(canary, "run", side_effect=AssertionError("ran")):
            self.assertIsNone(runcli.canary_problem(a, fixture_of("trivial")))
        self.assertFalse(hasattr(a, "canaries"))

    def test_a_real_driver_keeps_the_result_for_the_records(self):
        a = types.SimpleNamespace(driver="claude")
        self.assertIsNone(runcli.canary_problem(a, fixture_of("trivial")))
        self.assertTrue(a.canaries["ok"])
        self.assertEqual(a.canaries["board"], "ok")
        self.assertEqual(a.canaries["checker_sha256"], fixture_of("trivial").checker_sha256())

    def test_a_real_driver_is_refused_when_a_canary_fails(self):
        a = types.SimpleNamespace(driver="claude")
        with mock.patch.object(board, "conflicts", lambda versions: []):
            problem = runcli.canary_problem(a, fixture_of("trivial"))
        self.assertIn("canary", problem)
        self.assertIn("double claim", problem)

    def test_the_record_and_the_ledger_row_say_the_canaries_ran(self):
        tmp = tempfile.mkdtemp(prefix="canary-test-")
        self.addCleanup(shutil.rmtree, tmp, True)
        suite = types.SimpleNamespace(results_root=tmp, args=types.SimpleNamespace(results_dir=tmp))
        rec = {"run_id": "r1", "scenario": "trivial", "arm": "B0", "outcome": "pass", "valid": True, "spend": {"usd": 0.0}}
        run.Suite.write_record(suite, rec)
        run.Suite.write_record(suite, dict(rec, run_id="r2", canaries={"ok": True}))
        with open(os.path.join(tmp, "LEDGER.md")) as f:
            first, second = f.read().splitlines()
        self.assertNotIn("canaries", first)
        self.assertTrue(second.endswith("| canaries ok"), second)


if __name__ == "__main__":
    unittest.main()
