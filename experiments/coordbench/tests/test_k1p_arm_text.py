"""The draft arm K1P (K1 plus a patience rule, #3060) differs from K1 in one rule only, and meets the parity rules.

The owner decided on 2026-12-22 that the rule "wait at most 60 seconds for a helper, then do the work yourself" is its own arm and
not part of K1, so the pre-registered K1 comparison stays clean and the effect of the rule is measured alone. The text lives in
arms-draft/ and arms/K1.md is not touched. Nothing here uses a model or the network."""
import os
import re
import sys
import unittest

from helpers import BENCH
ARMS = os.path.join(BENCH, "arms")
DRAFT = os.path.join(BENCH, "arms-draft")
if BENCH not in sys.path:
    sys.path.insert(0, BENCH)
import draftarms


def body(path):
    """The arm text without its leading HTML comment, with line breaks folded to single spaces."""
    text = open(path, encoding="utf-8").read()
    text = re.sub(r"<!--.*?-->", "", text, flags=re.S)
    return " ".join(text.split())


class K1PArm(unittest.TestCase):
    def test_k1p_is_a_draft_and_arms_has_no_k1p(self):
        self.assertTrue(os.path.exists(os.path.join(DRAFT, "K1P.md")))
        self.assertFalse(os.path.exists(os.path.join(ARMS, "K1P.md")), "K1P stays outside the pinned arms/ directory")

    def test_the_only_differences_from_k1_are_the_name_and_the_patience_rule(self):
        k1 = body(os.path.join(ARMS, "K1.md"))
        k1p = body(os.path.join(DRAFT, "K1P.md"))
        old = ("Do not wait more than 5 minutes in total for any one result; "
               "if it has not come by then, do the part that you can do without it and go on.")
        new = ("Wait at most 60 seconds for a helper's answer; "
               "if it has not come by then, do that work yourself and go on.")
        self.assertIn(old, k1)
        self.assertEqual(k1.replace(old, new).replace("Arm K1.", "Arm K1P.", 1), k1p)

    def test_the_patience_rule_is_stated_once_with_its_limit(self):
        k1p = body(os.path.join(DRAFT, "K1P.md"))
        self.assertEqual(k1p.count("Wait at most 60 seconds"), 1)
        self.assertNotIn("5 minutes", k1p, "the K1 limit is replaced, not stacked")

    def test_k1p_passes_every_parity_check(self):
        problems, report = draftarms.parity(ARMS, DRAFT, ("B2", "K1P"), 0.15)
        self.assertEqual(problems, [], "\n".join(report))


if __name__ == "__main__":
    unittest.main()
