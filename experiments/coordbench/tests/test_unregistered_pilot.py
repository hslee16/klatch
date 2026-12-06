"""The pilot may run without the signed pre-registration (#1365, owner decision 2026-12-06), and nothing else may."""
import os
import tempfile
import types
import unittest
from unittest import mock

from helpers import BENCH  # noqa: F401
import run
import pilot_b1


def ns(**kw):
    d = dict(budget_approved_in="x.json", model="m1", committed_facts=False, preregistration="/nonexistent/none.json",
             claude_bin="claude", max_turns=3, max_run_usd=1.0, max_suite_usd=5.0, klatch_bin=None,
             suite_id=pilot_b1.SUITE_ID, unregistered_pilot=True, approval={"billing_mode": "api"})
    d.update(kw)
    return types.SimpleNamespace(**d)


class Guard(unittest.TestCase):
    def drive(self, a):
        fx = types.SimpleNamespace(agents=["a", "b", "c"])
        with mock.patch.object(run, "resolve_caps", return_value=(1.0, 5.0)), \
                mock.patch.dict(os.environ, {"ANTHROPIC_API_KEY": "k"}):
            return run._claude_driver(a, fx)

    def test_a_missing_record_still_refuses_an_ordinary_paid_run(self):
        driver, why = self.drive(ns(unregistered_pilot=False))
        self.assertIsNone(driver)
        self.assertIn("pre-registration", why)

    def test_the_pilot_suite_passes_without_a_record_and_says_so(self):
        a = ns()
        driver, why = self.drive(a)
        self.assertIsNone(why)
        self.assertIsNotNone(driver)
        self.assertIn("not an M0 result", a.prereg["status"])
        self.assertIsNone(a.prereg["signed_by"])

    def test_any_other_suite_is_refused_even_with_the_flag(self):
        driver, why = self.drive(ns(suite_id="m0-real"))
        self.assertIsNone(driver)
        self.assertIn("--unregistered-pilot", why)

    def test_the_flag_exists_and_defaults_off(self):
        import runcli
        a = runcli.parse_args(["--fixture", "trivial", "--suite-id", "t1"])
        self.assertFalse(a.unregistered_pilot)


if __name__ == "__main__":
    unittest.main()
