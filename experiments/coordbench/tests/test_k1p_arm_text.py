"""The draft arm K1P (K1 plus a patience rule, #3060) differs from K1 in one rule only, and meets the parity rules.

The owner decided on 2026-12-22 that the rule "wait at most 60 seconds for a helper, then do the work yourself" is its own arm and
not part of K1, so the pre-registered K1 comparison stays clean and the effect of the rule is measured alone. The text lives in
arms/K1P.md since the owner registered it with the cost rule on 2026-12-27; arms/K1.md is not touched. Nothing here uses a model
or the network."""
import os
import re
import sys
import unittest
from types import SimpleNamespace

from helpers import BENCH
ARMS = os.path.join(BENCH, "arms")
DRAFT = os.path.join(BENCH, "arms-draft")
RULE = os.path.join(BENCH, "COST-RULE-3060-L.md")
if BENCH not in sys.path:
    sys.path.insert(0, BENCH)
sys.path.insert(0, ARMS)
import draftarms
import preregister
import runexec


def body(path):
    """The arm text without its leading HTML comment, with line breaks folded to single spaces."""
    text = open(path, encoding="utf-8").read()
    text = re.sub(r"<!--.*?-->", "", text, flags=re.S)
    return " ".join(text.split())


class K1PArm(unittest.TestCase):
    def test_k1p_is_an_arm_run_py_accepts(self):
        self.assertTrue(os.path.exists(os.path.join(ARMS, "K1P.md")))
        self.assertFalse(os.path.exists(os.path.join(BENCH, "arms-draft", "K1P.md")))

    def test_k1p_is_set_up_like_k1_with_no_klatch_init(self):
        for arm, want in (("K1", 0), ("K1P", 0), ("K2", 1)):
            calls = []
            run = SimpleNamespace(arm=arm, khome="h", kkeys="k", scratch="s", a=SimpleNamespace(klatch_bin="bin"),
                                  clones={"a": "d"}, is_shared=False, klatch_init=lambda *x: calls.append(x))
            runexec.RunExecution.init_klatch_members(run)
            self.assertEqual(len(calls), want, arm)

    def test_the_cost_rule_can_be_recorded(self):
        text = preregister._plan_text(RULE)
        self.assertIn("Registered by the owner", text)

    def test_the_only_differences_from_k1_are_the_name_and_the_patience_rule(self):
        k1 = body(os.path.join(ARMS, "K1.md"))
        k1p = body(os.path.join(ARMS, "K1P.md"))
        old = ("Do not wait more than 5 minutes in total for any one result; "
               "if it has not come by then, do the part that you can do without it and go on.")
        new = ("Wait at most 60 seconds for a helper's answer; "
               "if it has not come by then, do that work yourself and go on.")
        self.assertIn(old, k1)
        self.assertEqual(k1.replace(old, new).replace("Arm K1.", "Arm K1P.", 1), k1p)

    def test_the_patience_rule_is_stated_once_with_its_limit(self):
        k1p = body(os.path.join(ARMS, "K1P.md"))
        self.assertEqual(k1p.count("Wait at most 60 seconds"), 1)
        self.assertNotIn("5 minutes", k1p, "the K1 limit is replaced, not stacked")

    def test_k1p_passes_every_parity_check(self):
        # the set it was registered against: the base arms, the draft B2 and K1P
        problems, report = draftarms.parity(ARMS, DRAFT, ("B2", "K1P"), 0.15)
        self.assertEqual(problems, [], "\n".join(report))


if __name__ == "__main__":
    unittest.main()
