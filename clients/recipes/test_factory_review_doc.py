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


# the approved wording, one list per subsection; a reword edits this list
WORDS = {
    "#2004 decisions": (lambda: sub(2004), [
        r"decisions\.", r"`decision:`", r"`klatch find", r"`closed #N ok`", r"run end",
        r"(?i)no scope tag|not a scope tag|does not carry a scope", r"(?i)outside any run",
        r"(?i)obey.*(guidance|tracker)|(guidance|tracker).*obey",
    ]),
    "#2006 backend": (lambda: sub(2006), [
        r"KLATCH_IDENTITY_FILE", r"KLATCH_KEY_DIR", r"SessionEnd", r"anchor done", r"klatch init", r"launcher-demo\.sh",
        r"(?i)new bundle (for|per) (each|every) launch", r"(?i)api key",
        r"claude-code-worker\.py[^.]*(not|never) (a )?(tested|in CI)",
        r"codex_identity\.rs", r"coordbench", r"(?i)no new stub",
    ]),
    "#2007 outcomes": (lambda: sub(2007), [
        r"`clean`", r"`automated-fixes`", r"`human-edits`", r"`human-authored`", r"`job\.closed`",
        r"(?i)classification.*(comes from|input).*(factory|tracker)|(factory|tracker).*classif",
        r"(?i)waits for a real factory run", r"(?i)script, never (core|a dashboard)",
    ]),
    "#2008 review queue": (lambda: sub(2008), [
        r"(?i)no merge (method|command)", r"(?i)merge words are records", r"(?i)survives the worker", r"proto/scripts/team",
        r"(?i)closes its own `review:` ask|close its own `review:` ask", r"`merged: #N`.*(drops|hides)", r"(?i)expired",
        r"(?i)token scope", r"(?i)branch protection", r"#2033", r"#2034",
    ]),
}


class Backend(unittest.TestCase):
    def test_the_proofs_are_existing_ones(self):
        self.assertTrue(os.path.exists(os.path.join(TESTS_DIR, "codex_identity.rs")))
        self.assertTrue(os.path.exists(os.path.join(ROOT, "experiments", "coordbench", "fake_agent.py")))
        self.assertTrue(os.path.exists(os.path.join(HERE, "launcher-demo.sh")))


class ReviewQueue(unittest.TestCase):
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


class Whole(unittest.TestCase):
    def test_the_approved_wording_is_there(self):
        for part, (text, patterns) in WORDS.items():
            found = text()
            for pattern in patterns:
                with self.subTest(part=part, words=pattern):
                    self.assertRegex(found, pattern)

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
