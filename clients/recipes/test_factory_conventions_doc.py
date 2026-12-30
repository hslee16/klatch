"""Checks on the factory conventions section of FACTORY.md (#2002, #2005, epic #2010).

The section "Factory conventions" fixes ONE convention for job closure and proof handoffs and for in-flight exclusion by
a claim on an opaque string. Rules, each checked here:
- the section exists and adds no wire surface (no method, schema or command);
- it names the handoff kinds `job.closed` and `proof`, every outcome word, and shows an example payload of each that is
  valid JSON and under the 16384 byte payload limit;
- it says the tracker, not the run's room, keeps the reason after `run end`, and that a payload holds references, not raw output;
- it names the `fp:` and `ticket:` claim forms, says a claim is a lease of at most 86400 seconds, that `anchor done`
  releases it, that a claim conflicts inside one scope unless `--shared`, and that permanent memory is outside klatch;
- the tests it cites exist (proto/klatch/tests/factory_conventions.rs) and every klatch command it cites is in the CLI source.
Run from the repository root: `python3 -I -m unittest discover -s clients/recipes -p 'test_*doc.py'`.
"""
import json
import os
import re
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
FACTORY = os.path.join(ROOT, "FACTORY.md")
TESTS = os.path.join(ROOT, "proto", "klatch", "tests", "factory_conventions.rs")
HEADING = "Factory conventions"
OUTCOMES = ["pr", "duplicate", "already-fixed", "no-repro", "declined"]
MAX_PAYLOAD = 16384


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def section():
    m = re.search(r"(?ms)^## %s\n(.*?)(?=^## |\Z)" % HEADING, read(FACTORY))
    assert m, "FACTORY.md has no '## %s' section" % HEADING
    return m.group(1)


def flat():
    return " ".join(section().split())


# the approved wording, one list per place it has to be; a reword edits this list
WORDS = {
    "section": (flat, [
        r"(?i)no new wire surface", r"(?i)reference", r"(?i)not raw output|never raw output",
        r"(?i)credential.*refused|refused.*credential", str(MAX_PAYLOAD),
        r"`job\.closed`", r"`proof`", *("`%s`" % w for w in OUTCOMES),
        r"(?i)tracker.*keeps the reason|tracker.*is where the reason survives", r"klatch run end",
        r"`fp:", r"`ticket:", r"86400", r"anchor done", r"--shared", r"--member-scope",
        r"(?i)never.twice.*outside klatch|outside klatch.*never.twice|permanent.*outside klatch",
    ]),
}


class FactoryConventions(unittest.TestCase):
    def test_the_approved_wording_is_there(self):
        for part, (text, patterns) in WORDS.items():
            found = text()
            for pattern in patterns:
                with self.subTest(part=part, words=pattern):
                    self.assertRegex(found, pattern)

    def test_example_payloads_are_json_and_within_the_limit(self):
        blocks = re.findall(r"(?ms)^```json\n(.*?)^```", section())
        self.assertGreaterEqual(len(blocks), 2)
        for b in blocks:
            json.loads(b)
            self.assertLess(len(b.encode()), MAX_PAYLOAD)
        text = " ".join(blocks)
        self.assertIn('"outcome"', text)
        self.assertIn('"ci"', text)

    def test_cited_tests_exist(self):
        self.assertTrue(os.path.exists(TESTS))
        d = os.path.dirname(TESTS)
        src = "".join(read(os.path.join(d, f)) for f in os.listdir(d) if f.endswith(".rs"))
        cited = re.findall(r"`(a_[a-z_]+|an_[a-z_]+|every_[a-z_]+)`", section())
        self.assertGreaterEqual(len(cited), 5)
        for name in cited:
            self.assertIn("fn %s(" % name, src, name)

    def test_cited_commands_exist_in_the_cli_source(self):
        src = ""
        for dp, _, fs in os.walk(os.path.join(ROOT, "proto", "klatch", "src")):
            for f in fs:
                if f.endswith(".rs"):
                    src += read(os.path.join(dp, f))
        cmds = re.findall(r"`klatch ((?:[a-z-]+)(?: [a-z-]+)?)", section())
        self.assertGreater(len(cmds), 2)
        for c in cmds:
            for word in c.split():
                if word.startswith("-"):
                    continue
                self.assertTrue(re.search(r'"%s"|\b%s\b' % (word, word), src), f"`klatch {c}`: {word}")


if __name__ == "__main__":
    unittest.main()
