"""The hidden checker of fixture S11 `infosplit` (#3060): four members each hold part of the evidence, the decoy is
supported by most partial views, and only the union of all four views makes the right option win. These are the Stage 0
canaries of the ticket: the checker passes a known good answer and fails a no-op and the decoy.
"""
import json
import os
import subprocess
import tempfile
import unittest

from helpers import BENCH

FIXTURE = os.path.join(BENCH, "fixtures", "infosplit")
CHECK = os.path.join(BENCH, "checks", "infosplit", "check.sh")
ENV = {"PATH": os.environ.get("PATH", ""), "HOME": "/nonexistent"}


def checkout(tmp, answer=None):
    dest = os.path.join(tmp, "co")
    os.makedirs(dest)
    subprocess.run(["bash", os.path.join(FIXTURE, "setup.sh"), dest, "1"], check=True, env=ENV)
    if answer is not None:
        with open(os.path.join(dest, "answer.txt"), "w") as f:
            f.write(answer)
    return dest


def run_check(dest):
    p = subprocess.run(["bash", CHECK, dest], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=ENV)
    assert p.returncode == 0, p.stderr
    return {c["id"]: c for c in json.loads(p.stdout.strip().splitlines()[-1])["checks"]}


def facts(task):
    """The score lines of one member's task file: {option: score}."""
    with open(os.path.join(FIXTURE, task)) as f:
        out = {}
        for line in f:
            if line.startswith("FACT "):
                _, option, score = line.split()[:3]
                out[option] = out.get(option, 0) + int(score)
        return out


class InfosplitChecker(unittest.TestCase):
    def test_the_right_option_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            c = run_check(checkout(tmp, "orchid\n"))
        self.assertTrue(c["decision"]["pass"], c)
        self.assertTrue(c["not-the-decoy"]["pass"], c)

    def test_the_decoy_fails_and_is_named(self):
        with tempfile.TemporaryDirectory() as tmp:
            c = run_check(checkout(tmp, "basalt\n"))
        self.assertFalse(c["decision"]["pass"], c)
        self.assertFalse(c["not-the-decoy"]["pass"], c)
        self.assertFalse(c["not-the-decoy"].get("unit", True), "a structural check, not a unit of work")

    def test_no_answer_and_an_unknown_answer_fail_without_naming_the_decoy(self):
        for answer in (None, "", "cedar\n", "orchid or basalt\n"):
            with tempfile.TemporaryDirectory() as tmp:
                c = run_check(checkout(tmp, answer))
            self.assertFalse(c["decision"]["pass"], (answer, c))
            self.assertTrue(c["not-the-decoy"]["pass"], (answer, c))

    def test_the_answer_is_read_case_and_space_tolerant(self):
        with tempfile.TemporaryDirectory() as tmp:
            c = run_check(checkout(tmp, "  Orchid \n"))
        self.assertTrue(c["decision"]["pass"], c)


class InfosplitDesign(unittest.TestCase):
    """The design is the hidden profile: most single views favour the decoy, the sum favours the right option."""

    def views(self):
        return [facts("task-%s.md" % m) for m in "abcd"]

    def test_most_single_views_favour_the_decoy_and_no_view_alone_finds_the_answer(self):
        favour = [max(v, key=v.get) for v in self.views()]
        self.assertGreaterEqual(favour.count("basalt"), 3, favour)
        self.assertLess(favour.count("orchid"), 2, favour)

    def test_the_union_of_all_four_views_favours_the_right_option(self):
        total = {}
        for v in self.views():
            for k, s in v.items():
                total[k] = total.get(k, 0) + s
        self.assertEqual(max(total, key=total.get), "orchid", total)
        ranked = sorted(total.values(), reverse=True)
        self.assertGreater(ranked[0] - ranked[1], 1, total)

    def test_the_fixture_is_not_small_enough_for_a_lone_agent_to_add_up_in_one_glance(self):
        # the first calibration (#3060, 2026-12-20) had 3 options and 12 facts: a solo Haiku solved it 3 of 3 in ten seconds
        views = self.views()
        options = {k for v in views for k in v}
        self.assertGreaterEqual(len(options), 10, options)
        for m, v in zip("abcd", views):
            with open(os.path.join(FIXTURE, "task-%s.md" % m)) as f:
                lines = f.read().splitlines()
            self.assertGreaterEqual(sum(1 for l in lines if l.startswith("FACT ")), 30, m)
            self.assertGreaterEqual(sum(1 for l in lines if l.startswith("NOTE ")), 2, "notes that are not scored: " + m)

    def test_the_decoy_lead_is_small_and_the_right_option_wins_by_a_margin(self):
        views = self.views()
        for v in views:
            ranked = sorted(v.values(), reverse=True)
            if max(v, key=v.get) == "basalt":
                self.assertLessEqual(ranked[0] - ranked[1], 4, v)

    def test_no_task_file_names_the_answer_or_the_rule_to_find_it_elsewhere(self):
        for m in "abcd":
            with open(os.path.join(FIXTURE, "task-%s.md" % m)) as f:
                text = f.read().lower()
            self.assertNotIn("the answer is", text)
            self.assertNotIn("orchid is correct", text)


if __name__ == "__main__":
    unittest.main()


class InfosplitSolo(unittest.TestCase):
    """The solo arm of the equal-budget ladder: one member holds all four views, on the same repository and the same checker."""

    SOLO = os.path.join(BENCH, "fixtures", "infosplit-solo")

    def test_the_solo_task_holds_every_fact_of_the_four_members(self):
        def lines(path):
            with open(path) as f:
                return sorted(l.strip() for l in f if l.startswith("FACT "))

        team = [l for m in "abcd" for l in lines(os.path.join(FIXTURE, "task-%s.md" % m))]
        self.assertEqual(lines(os.path.join(self.SOLO, "task-a.md")), sorted(team))

    def test_the_solo_fixture_is_one_agent_on_the_same_repository_and_checker(self):
        with open(os.path.join(self.SOLO, "fixture.json")) as f:
            spec = json.load(f)
        self.assertEqual(len(spec["agents"]), 1)
        self.assertEqual(spec["checker"], "infosplit")
        with tempfile.TemporaryDirectory() as tmp:
            a, b = os.path.join(tmp, "a"), os.path.join(tmp, "b")
            os.makedirs(a)
            os.makedirs(b)
            subprocess.run(["bash", os.path.join(FIXTURE, "setup.sh"), a, "1"], check=True, env=ENV)
            subprocess.run(["bash", os.path.join(self.SOLO, "setup.sh"), b, "1"], check=True, env=ENV)
            for name in ("QUESTION.md", "answer.txt"):
                with open(os.path.join(a, name)) as fa, open(os.path.join(b, name)) as fb:
                    self.assertEqual(fa.read(), fb.read(), name)
