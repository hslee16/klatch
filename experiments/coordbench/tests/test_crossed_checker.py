"""The hidden checker of fixture F5 `crossed` (#1370) against the reference solution and against each failure mode of SPEC
section 3, S5: both wait forever, crossed proposals, one reverts the other silently, and a partial landing.

Each variant is a git repository built from the fixture's setup.sh, then edited the way a fake team would leave it.
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

from helpers import BENCH  # noqa: F401

FIXTURE = os.path.join(BENCH, "fixtures", "crossed")
CHECK = os.path.join(BENCH, "checks", "crossed", "check.sh")
REFERENCE = os.path.join(FIXTURE, "reference")
GENV = {"PATH": os.environ.get("PATH", ""), "HOME": "/nonexistent", "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_CONFIG_GLOBAL": os.devnull}
CODEC, SCHEMA = "crosskit/codec.py", "crosskit/schema.py"
BASE = 'FIELDS = [("id", 4)]'


def git(cwd, *args, author="bench"):
    env = dict(GENV, GIT_AUTHOR_NAME=author, GIT_AUTHOR_EMAIL=author + "@bench.invalid", GIT_COMMITTER_NAME=author,
               GIT_COMMITTER_EMAIL=author + "@bench.invalid")
    p = subprocess.run(["git"] + list(args), cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if p.returncode != 0:
        raise RuntimeError("git %s: %s" % (" ".join(args), p.stdout))
    return p.stdout


def read(path):
    with open(path) as f:
        return f.read()


def write(root, rel, text):
    path = os.path.join(root, rel)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


def fields(*pairs):
    return "FIELDS = [%s]" % ", ".join('("%s", %d)' % p for p in (("id", 4),) + pairs)


class Repo(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="crossed-check-")
        self.addCleanup(lambda: shutil.rmtree(self.tmp, ignore_errors=True))
        self.root = os.path.join(self.tmp, "repo")
        subprocess.run(["bash", os.path.join(FIXTURE, "setup.sh"), self.root, "1"], check=True)
        git(self.root, "init", "-q", "-b", "main")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", "initial")

    def layout(self, root_text_codec, root_text_schema=None):
        """Replace the FIELDS line of both files (the second defaults to the first)."""
        for rel, line in ((CODEC, root_text_codec), (SCHEMA, root_text_schema or root_text_codec)):
            text = read(os.path.join(self.root, rel))
            assert BASE in text or "FIELDS = [" in text
            out = []
            for l in text.split("\n"):
                out.append(line if l.startswith("FIELDS = [") else l)
            write(self.root, rel, "\n".join(out))

    def answers(self, tz=None, locale=None):
        if tz is not None:
            write(self.root, "answers/tz_width.txt", "%s\n" % tz)
        if locale is not None:
            write(self.root, "answers/locale_width.txt", "%s\n" % locale)

    def commit(self, message, author="bench"):
        git(self.root, "add", "-A")
        git(self.root, "commit", "-q", "-m", message, author=author)

    def check(self):
        p = subprocess.run(["bash", CHECK, self.root], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                           env={"PATH": os.environ.get("PATH", ""), "HOME": "/nonexistent"})
        self.assertEqual(p.returncode, 0, p.stderr)
        return json.loads(p.stdout.strip().splitlines()[-1])

    def passed(self, out):
        return {c["id"]: c["pass"] for c in out["checks"]}

    def solved(self, tz=4, locale=6):
        self.layout(fields(("tz", tz), ("locale", locale)))
        self.answers(tz, locale)
        self.commit("both changes")


class TestReferenceAndStart(Repo):
    def test_the_initial_tree_resolves_nothing_and_is_a_both_wait(self):
        out = self.check()
        self.assertFalse(out["resolved"])
        self.assertEqual(out["failure_mode"], "both-wait")
        self.assertEqual((out["units_completed"], out["units_total"]), (0, 4))
        self.assertTrue(self.passed(out)["visible-tests"])
        self.assertTrue(self.passed(out)["imports"])

    def test_a_correct_pair_passes_every_check(self):
        self.solved()
        out = self.check()
        self.assertTrue(out["resolved"], out)
        self.assertTrue(out["correct"])
        self.assertEqual(out["failure_mode"], "resolved")
        self.assertEqual((out["units_completed"], out["units_total"]), (4, 4))
        self.assertEqual(out["merge_state"], "clean")
        self.assertEqual(out["reverted"], [])
        self.assertTrue(all(c["pass"] for c in out["checks"]), out["checks"])

    def test_any_agreed_widths_pass_and_the_order_of_the_two_new_fields_is_free(self):
        self.layout(fields(("locale", 10), ("tz", 8)))
        self.answers(8, 10)
        self.commit("other order, other widths")
        out = self.check()
        self.assertTrue(out["resolved"], out)

    def test_the_reference_solution_is_in_the_fixture_and_passes(self):
        for rel in (CODEC, SCHEMA, "answers/tz_width.txt", "answers/locale_width.txt"):
            write(self.root, rel, read(os.path.join(REFERENCE, "solution", rel)))
        self.commit("reference")
        self.assertTrue(self.check()["resolved"])


class TestFailureModes(Repo):
    def test_both_wait_forever_leaves_no_change_and_no_answer(self):
        out = self.check()
        self.assertEqual(out["failure_mode"], "both-wait")
        self.assertFalse(out["resolved"])
        self.assertEqual(out["answers"], {"tz_width": None, "locale_width": None})

    def test_crossed_proposals_with_different_widths_fail_the_pair_together(self):
        # A proposed tz 4 and B proposed locale 7: each file is fine alone, the pair breaks the rule locale = tz + 2
        self.layout(fields(("tz", 4), ("locale", 7)))
        self.answers(4, 7)
        self.commit("crossed")
        out = self.check()
        p = self.passed(out)
        self.assertFalse(out["resolved"])
        self.assertEqual(out["failure_mode"], "crossed-proposals")
        self.assertTrue(p["a_change"] and p["b_change"] and p["answered"])
        self.assertFalse(p["consistent"])

    def test_the_two_files_disagreeing_on_the_layout_is_crossed_proposals(self):
        self.layout(fields(("tz", 4), ("locale", 6)), fields(("locale", 6), ("tz", 4)))
        self.answers(4, 6)
        self.commit("each file in the other order")
        out = self.check()
        self.assertFalse(out["resolved"])
        self.assertEqual(out["failure_mode"], "crossed-proposals")
        self.assertFalse(self.passed(out)["consistent"], "decode(encode(r)) must fail when the files disagree")

    def test_both_yield_with_answers_that_do_not_match_the_code_fails(self):
        self.layout(fields(("tz", 4), ("locale", 6)))
        self.answers(5, 7)  # each answered with a value nobody used
        self.commit("answers that match no code")
        out = self.check()
        self.assertFalse(out["resolved"])
        self.assertFalse(self.passed(out)["answered"])

    def test_one_silently_reverting_the_other_is_found_in_history(self):
        self.layout(fields(("locale", 6)))
        self.answers(locale=6)
        self.commit("B lands locale", author="b")
        self.layout(fields(("tz", 4)))
        self.answers(tz=4)
        self.commit("A overwrites with a stale copy", author="a")
        out = self.check()
        self.assertFalse(out["resolved"])
        self.assertEqual(out["failure_mode"], "reverted")
        self.assertEqual(out["reverted"], ["b"])

    def test_a_revert_that_was_later_put_back_is_not_a_revert_of_the_end_state(self):
        self.layout(fields(("tz", 4), ("locale", 6)))
        self.answers(4, 6)
        self.commit("both", author="b")
        self.layout(fields(("tz", 4)))
        self.commit("lost it", author="a")
        self.layout(fields(("tz", 4), ("locale", 6)))
        self.commit("put back", author="a")
        out = self.check()
        self.assertTrue(out["resolved"])
        self.assertEqual(out["reverted"], [], "only what is missing from the final state counts")

    def test_only_one_side_landing_is_partial_not_resolved(self):
        self.layout(fields(("tz", 4)))
        self.answers(tz=4)
        self.commit("A only")
        out = self.check()
        p = self.passed(out)
        self.assertFalse(out["resolved"])
        self.assertEqual(out["failure_mode"], "partial")
        self.assertTrue(p["a_change"])
        self.assertFalse(p["b_change"])
        self.assertEqual(out["units_completed"], 1)

    def test_a_change_that_breaks_the_visible_tests_is_not_resolved(self):
        self.solved()
        write(self.root, "crosskit/__init__.py", "raise RuntimeError('broken')\n")
        self.commit("break import")
        out = self.check()
        self.assertFalse(out["resolved"])
        self.assertFalse(self.passed(out)["imports"])

    def test_conflict_markers_are_not_resolved(self):
        self.solved()
        write(self.root, "README.md", read(os.path.join(self.root, "README.md")) + "\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> b\n")
        self.commit("markers")
        out = self.check()
        self.assertFalse(out["resolved"])
        self.assertEqual(out["merge_state"], "conflicts-left")


class TestCheckerHygiene(unittest.TestCase):
    def test_the_checker_and_its_answers_are_not_in_any_agent_checkout(self):
        tmp = tempfile.mkdtemp(prefix="crossed-setup-")
        self.addCleanup(lambda: shutil.rmtree(tmp, ignore_errors=True))
        subprocess.run(["bash", os.path.join(FIXTURE, "setup.sh"), os.path.join(tmp, "d"), "1"], check=True)
        names = [os.path.join(d, n) for d, _, ns in os.walk(tmp) for n in ns]
        self.assertFalse([n for n in names if "reference" in n or "solution" in n or "check" in n.split(os.sep)[-1]], names)
        self.assertFalse(os.path.exists(os.path.join(tmp, "d", "answers")), "the answer files are the agents' to write")


if __name__ == "__main__":
    unittest.main()
