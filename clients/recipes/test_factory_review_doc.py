"""Checks on the decisions, backend, outcome and review queue conventions of FACTORY.md (#2004, #2006, #2007, #2008, epic #2010).

Four subsections of "Factory conventions", each checked here:
- #2004 owner decisions: a decisions room outside any run, a `decision:` ask, `klatch find` first, `closed #N ok`, no scope tag
  on an answer, and the reason a run room cannot hold it (`run end` deletes it);
- #2006 backend contract: only the bundle path in KLATCH_IDENTITY_FILE, a new bundle per launch, no KLATCH_KEY_DIR or API key
  in the worker environment, hooks by `klatch init`, SessionEnd revokes, `anchor done`; launcher-demo.sh is the tested flow and
  claude-code-worker.py is said not to be one; the proofs are the Codex identity test and the coordbench fake driver;
- #2007 outcome words: clean, automated-fixes, human-edits, human-authored; the input comes from the factory or tracker; a
  history report waits for a real run and is a script, never core or a dashboard;
- #2008 review queue: klatch has no merge method, the worker allowlist of proto/scripts/team has no merge command (checked
  against the real text of that script), the gaps are listed with their issue numbers, and what is outside klatch is named.
No wire surface, schema or command is added. Every test the text cites exists. No em dash.
Run from the repository root: `python3 -I -m unittest discover -s clients/recipes -p 'test_*doc.py'`.
"""
import os
import re
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
FACTORY = os.path.join(ROOT, "FACTORY.md")
TEAM = os.path.join(ROOT, "proto", "scripts", "team")
TESTS_DIR = os.path.join(ROOT, "proto", "klatch", "tests")
EM_DASH = chr(0x2014)


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def conventions():
    m = re.search(r"(?ms)^## Factory conventions\n(.*?)(?=^## |\Z)", read(FACTORY))
    assert m, "no Factory conventions section"
    return m.group(1)


def sub(ticket):
    m = re.search(r"(?ms)^### [^\n]*\(#%s[,)][^\n]*\n(.*?)(?=^### |\Z)" % ticket, conventions())
    assert m, "no subsection for #%s" % ticket
    return " ".join(m.group(1).split())


def all_tests():
    src = ""
    for f in os.listdir(TESTS_DIR):
        if f.endswith(".rs"):
            src += read(os.path.join(TESTS_DIR, f))
    return src


def allowlist():
    m = re.search(r"(?ms)^default_allowed\(\) \{.*?^\}", read(TEAM))
    assert m, "proto/scripts/team has no default_allowed function"
    return m.group(0)


class Decisions(unittest.TestCase):
    def test_the_convention(self):
        t = sub(2004)
        for needle in ("decisions.", "`decision:`", "`klatch find", "`closed #N ok`", "run end"):
            self.assertIn(needle, t, needle)
        self.assertRegex(t.lower(), r"no scope tag|not a scope tag|does not carry a scope")
        self.assertRegex(t.lower(), r"outside any run")
        self.assertRegex(t.lower(), r"obey.*(guidance|tracker)|(guidance|tracker).*obey")


class Backend(unittest.TestCase):
    def test_the_contract(self):
        t = sub(2006)
        for needle in ("KLATCH_IDENTITY_FILE", "KLATCH_KEY_DIR", "SessionEnd", "anchor done","klatch init", "launcher-demo.sh"):
            self.assertIn(needle, t, needle)
        self.assertRegex(t.lower(), r"new bundle (for|per) (each|every) launch")
        self.assertRegex(t.lower(), r"api key")

    def test_claude_code_worker_is_not_called_tested(self):
        t = sub(2006)
        self.assertRegex(t, r"claude-code-worker\.py[^.]*(not|never) (a )?(tested|in CI)")

    def test_the_proofs_are_existing_ones_and_not_claude_code_specific(self):
        t = sub(2006)
        self.assertIn("codex_identity.rs", t)
        self.assertIn("coordbench", t)
        self.assertTrue(os.path.exists(os.path.join(TESTS_DIR, "codex_identity.rs")))
        self.assertTrue(os.path.exists(os.path.join(ROOT, "experiments", "coordbench", "fake_agent.py")))
        self.assertTrue(os.path.exists(os.path.join(HERE, "launcher-demo.sh")))
        self.assertRegex(t.lower(), r"no new stub")


class Outcomes(unittest.TestCase):
    def test_words_and_limits(self):
        t = sub(2007)
        for w in ("clean", "automated-fixes", "human-edits", "human-authored"):
            self.assertIn("`%s`" % w, t, w)
        low = t.lower()
        self.assertRegex(low, r"classification.*(comes from|input).*(factory|tracker)|(factory|tracker).*classif")
        self.assertRegex(low, r"waits for a real factory run")
        self.assertRegex(low, r"script, never (core|a dashboard)")
        self.assertIn("`job.closed`", t)


class ReviewQueue(unittest.TestCase):
    def test_what_klatch_does(self):
        t = sub(2008)
        low = t.lower()
        self.assertRegex(low, r"no merge (method|command)")
        self.assertRegex(low, r"merge words are records")
        self.assertRegex(low, r"survives the worker")
        self.assertIn("proto/scripts/team", t)

    def test_the_worker_allowlist_has_no_merge_command(self):
        a = allowlist()
        self.assertNotRegex(a, r"gh pr merge")
        self.assertNotRegex(a, r"gh pr (edit|close|ready|review)")
        self.assertNotRegex(a, r"gh api[^,\n]*\*")
        self.assertIn("gh pr create", a)
        # the only merge rule is the local `git merge`, and the only push rule is the worker's branch. This pins the rules; it
        # does not say a worker cannot merge: code run through cargo or a script can (#2406)
        self.assertEqual(re.findall(r"merge", a), ["merge"])
        self.assertIn("git merge", a)
        self.assertNotRegex(a, r"git push[^,\n]*\*")

    def test_the_gaps_are_listed_with_issue_numbers_and_what_is_outside(self):
        t = sub(2008)
        low = t.lower()
        self.assertRegex(low, r"closes its own `review:` ask|close its own `review:` ask")
        self.assertRegex(t, r"`merged: #N`.*(drops|hides)")
        self.assertRegex(low, r"expired")
        self.assertRegex(low, r"token scope")
        self.assertRegex(low, r"branch protection")
        for issue in ("#2033", "#2034"):
            self.assertIn(issue, t)


class Whole(unittest.TestCase):
    def test_cited_tests_exist(self):
        src = all_tests()
        cited = set()
        for n in (2004, 2006, 2007, 2008):
            cited |= {c for c in re.findall(r"`([a-z][a-z0-9_]{25,})`", sub(n)) if not c.startswith("test_")}
        self.assertGreaterEqual(len(cited), 10)
        for name in cited:
            self.assertIn("fn %s(" % name, src, name)

    def test_no_wire_surface_and_no_em_dash(self):
        self.assertNotIn(EM_DASH, conventions())
        self.assertIn("no new wire surface", " ".join(conventions().split()).lower())


if __name__ == "__main__":
    unittest.main()
