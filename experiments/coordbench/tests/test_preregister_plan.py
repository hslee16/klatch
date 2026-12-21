"""The plan-scoped pre-registration (#3060): a record that freezes one plan document and the fixtures of that plan only, signed
by the owner, so a paid run of that plan does not need the M0 sign-off of SPEC section 15 and the record cannot be used for any
other fixture. Fake driver and file checks only; nothing is spent."""
import json
import os
import shutil
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import fixture as fixture_mod
import preregister

PLAN = os.path.join(BENCH, "PREREG-3060.md")
PLAN_FIXTURES = ("infosplit", "infosplit-solo")


class PlanRecord(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="prereg-plan-test-")
        self.addCleanup(lambda: shutil.rmtree(self.dir, ignore_errors=True))
        self.plan = os.path.join(self.dir, "PLAN.md")
        shutil.copy(PLAN, self.plan)
        self.out = os.path.join(self.dir, "preregistration-3060.json")

    def sign(self, **kw):
        return preregister.sign_plan(self.plan, self.out, "the owner", fixtures=PLAN_FIXTURES, on="2026-12-20", **kw)

    def fx(self, name):
        return fixture_mod.Fixture(name)

    def test_the_plan_document_exists_and_is_not_a_draft_with_open_numbers(self):
        with open(PLAN) as f:
            text = f.read()
        self.assertEqual(preregister.open_items(text), 0)
        self.assertNotRegex(text, r"\bDRAFT\b")
        for word in ("infosplit", "infosplit-solo", "10 USD", "2 USD", "claude-haiku-5-5", "strictly between 0 and 100"):
            self.assertIn(word, text)

    def test_signing_pins_the_plan_hash_and_only_the_plans_fixtures(self):
        rec = self.sign()
        self.assertEqual(sorted(rec["fixtures"]), sorted(PLAN_FIXTURES))
        self.assertEqual(rec["plan"]["doc"], "PLAN.md")
        self.assertEqual(rec["signed_by"], "the owner")

    def test_a_signed_plan_record_lets_a_run_of_its_fixture_through(self):
        self.sign()
        for name in PLAN_FIXTURES:
            self.assertIsNone(preregister.problem(self.out, fixture=self.fx(name)), name)

    def test_the_record_is_refused_for_any_fixture_that_is_not_in_the_plan(self):
        self.sign()
        why = preregister.problem(self.out, fixture=self.fx("trivial"))
        self.assertIn("not part of", why or "")

    def test_a_change_to_the_plan_after_sign_off_is_refused(self):
        self.sign()
        with open(self.plan, "a") as f:
            f.write("\nRaise the cap to 100 USD.\n")
        why = preregister.problem(self.out, fixture=self.fx("infosplit"))
        self.assertIn("changed after sign-off", why or "")

    def test_a_plan_with_an_open_number_or_a_draft_marking_is_not_signed(self):
        for extra in ("\nThe cap is TO DECIDE (owner).\n", "\nThis plan is a DRAFT.\n"):
            with open(self.plan, "a") as f:
                f.write(extra)
            with self.assertRaises(preregister.PreregError):
                self.sign()
            self.assertFalse(os.path.exists(self.out))
            shutil.copy(PLAN, self.plan)

    def test_a_missing_plan_document_is_an_error_and_writes_nothing(self):
        os.remove(self.plan)
        with self.assertRaises(preregister.PreregError):
            self.sign()
        self.assertFalse(os.path.exists(self.out))


if __name__ == "__main__":
    unittest.main()
