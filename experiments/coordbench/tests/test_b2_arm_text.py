"""The draft arm B2 (a git-only protocol, #1463) meets the same parity rules as B0, B1, K1 and K2, without touching them.

The draft text lives in arms-draft/ (a new directory) so that nothing under arms/ changes. This test copies the real arm files
into a temporary directory, adds arms-draft/B2.md, treats B2 as a base arm and runs the real parity check (arms/check_parity.py,
imported, never edited). It also checks that the draft does not borrow another arm's tools or klatch words, uses the shared
message prefixes, and that no pinned file name is shadowed. Nothing here uses a model or the network."""
import os
import re
import shutil
import sys
import tempfile
import unittest

from helpers import BENCH
ARMS = os.path.join(BENCH, "arms")
DRAFT = os.path.join(BENCH, "arms-draft")
if ARMS not in sys.path:
    sys.path.insert(0, ARMS)
import check_parity as cp

NAMES = list(cp.BASE_ARMS) + list(cp.ROLE_ARMS) + ["common"]


class B2Parity(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="b2-parity-")
        for n in NAMES:
            shutil.copy(os.path.join(ARMS, n + ".md"), self.dir)
        shutil.copy(os.path.join(DRAFT, "B2.md"), self.dir)
        self.saved = cp.BASE_ARMS
        cp.BASE_ARMS = self.saved + ("B2",)

    def tearDown(self):
        cp.BASE_ARMS = self.saved
        shutil.rmtree(self.dir)

    def text(self):
        return cp.strip_comments(cp.read(self.dir, "B2"))

    def test_b2_draft_exists_and_arms_has_no_b2(self):
        self.assertTrue(os.path.exists(os.path.join(DRAFT, "B2.md")))
        self.assertFalse(os.path.exists(os.path.join(ARMS, "B2.md")), "B2 stays a draft outside the pinned arms/ directory")

    def test_clone_variant_passes_every_parity_check(self):
        problems, _ = cp.run_all(self.dir, 0.15)
        self.assertEqual(problems, [])

    def test_length_within_tolerance_of_both_means(self):
        words = {a: cp.words(cp.read(self.dir, a)) for a in self.saved}
        mean4 = sum(words.values()) / 4.0
        n = cp.words(cp.read(self.dir, "B2"))
        self.assertLessEqual(abs(n - mean4), 0.15 * mean4, "B2 is %d words, mean of the four existing arms %.1f" % (n, mean4))

    def test_outline_in_order(self):
        text = self.text()
        pos = [text.find(label) for label in cp.OUTLINE]
        self.assertNotIn(-1, pos)
        self.assertEqual(pos, sorted(pos))

    def test_shared_message_prefixes_used(self):
        for prefix in cp.SHARED_PREFIXES:
            self.assertIn(prefix, self.text())

    def test_no_other_arms_tools_and_no_klatch_words(self):
        text = self.text()
        for pat, _ in cp.ARM_TOOLS:
            self.assertIsNone(re.search(pat, text), pat)
        for pat in cp.KLATCH_WORDS:
            self.assertIsNone(re.search(pat, text, flags=re.I), pat)

    def test_only_allowed_placeholders(self):
        found = set(re.findall(r"\{\{([A-Z_]+)\}\}", self.text()))
        self.assertLessEqual(found, set(cp.COMMON_PLACEHOLDERS))

    def test_no_em_dash_and_no_tool_beyond_git_and_sleep(self):
        raw = open(os.path.join(DRAFT, "B2.md")).read()
        self.assertNotIn(chr(0x2014), raw)
        # the B arms' allowlist is files, git and sleep (drivers.allowed_tools): every command in backticks starts with one of them
        for cmd in re.findall(r"`([^`]*)`", self.text()):
            if cmd.startswith(("git ", "sleep ")):
                continue
            self.assertTrue(re.match(r"^(NAME|seeking:|answer:|handoff:|origin/main|done|working|TEXT)", cmd), cmd)

    def test_a_padded_b2_is_caught(self):
        with open(os.path.join(self.dir, "B2.md"), "a") as f:
            f.write(" more" * 200)
        problems, _ = cp.run_all(self.dir, 0.15)
        self.assertTrue(any(p.startswith("B2 is") for p in problems))

    def test_a_klatch_word_in_b2_is_caught(self):
        with open(os.path.join(self.dir, "B2.md"), "a") as f:
            f.write("\nSee the klatch room.\n")
        problems, _ = cp.run_all(self.dir, 0.15)
        self.assertTrue(any("B2" in p and "klatch" in p.lower() for p in problems))

    def test_composition_outside_the_section_is_identical(self):
        # run_all already builds every prompt; this names the property: B2 changes only the coordination section
        problems = cp.check_composition(self.dir)
        self.assertEqual(problems, [])


if __name__ == "__main__":
    unittest.main()
