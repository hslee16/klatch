"""Checks on the factory vocabulary section of FACTORY.md (#2001, epic #2010).

The section names the factory nouns klatch uses and maps each to an existing klatch object. Rules, each checked here:
- the section "Factory vocabulary" has one table row per term in TERMS, and no other term row;
- every row maps the term to at least one existing klatch object (room, claim, anchor, handoff, member, run, ...) or says
  `outside` (the factory's, not klatch's);
- the section says a line is not a run, and that the tracker item id is the anchor;
- the section is factory neutral: it names no tool of ORCHESTRATORS.md (a tool belongs in the overlap table);
- every klatch command and every repository file it cites exists (the command in the CLI source, the file on disk);
- any Gumloop mention in ORCHESTRATORS.md reads `not run` and says it is vendor desk research.
No wire surface is added by that section. Run from the repository root:
`python3 -I -m unittest discover -s clients/recipes -p 'test_*doc.py'`.
"""
import os
import re
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))
FACTORY = os.path.join(ROOT, "FACTORY.md")
ORCH = os.path.join(HERE, "ORCHESTRATORS.md")

TERMS = ["line", "job", "trigger", "owner", "worker", "backend", "proof", "review queue"]
OBJECTS = ["room", "claim", "anchor", "handoff", "member", "run"]
HEADING = "Factory vocabulary"


def read(p):
    with open(p, encoding="utf-8") as f:
        return f.read()


def section():
    m = re.search(r"(?ms)^## %s\n(.*?)(?=^## |\Z)" % HEADING, read(FACTORY))
    assert m, "FACTORY.md has no '## %s' section" % HEADING
    return m.group(1)


def rows():
    out = {}
    for line in section().splitlines():
        if line.startswith("|") and not line.startswith("|---"):
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            out[cells[0].strip("`").lower()] = cells
    out.pop("term", None)
    return out


class FactoryVocabulary(unittest.TestCase):
    def test_one_row_per_term_and_no_other(self):
        self.assertEqual(sorted(rows()), sorted(TERMS))

    def test_every_row_maps_to_a_klatch_object_or_says_outside(self):
        for term, cells in rows().items():
            self.assertGreaterEqual(len(cells), 3, term)
            mapped = " ".join(cells[1:]).lower()
            self.assertTrue(any(re.search(r"\b%ss?\b" % o, mapped) for o in OBJECTS) or "outside" in mapped, term)

    def test_each_object_is_used_somewhere(self):
        text = section().lower()
        for o in OBJECTS:
            self.assertRegex(text, r"\b%ss?\b" % o, o)

    def test_a_line_is_not_a_run(self):
        self.assertRegex(" ".join(section().split()), r"(?i)a line is not a run")

    def test_the_tracker_item_id_is_the_anchor(self):
        self.assertRegex(" ".join(section().split()), r"(?i)tracker item id is the anchor")

    def test_it_is_factory_neutral(self):
        for name in ("Orchestrator", "Gumloop", "Linear", "Slack", "Cursor", "Devin"):
            self.assertNotIn(name, section(), name)

    def test_no_wire_change_is_claimed_or_needed(self):
        self.assertIn("no new wire surface", " ".join(section().split()).lower())

    def test_the_other_terms_of_factory_md_agree(self):
        # the page outside the glossary uses `worker` and `run` as the glossary defines them: a run is bounded (create, end)
        outside = read(FACTORY).replace(section(), "")
        self.assertIn("klatch run create", outside)
        self.assertIn("klatch run end", outside)
        self.assertRegex(section(), r"klatch run create")

    def test_cited_commands_exist_in_the_cli_source(self):
        src = ""
        for dp, _, fs in os.walk(os.path.join(ROOT, "proto", "klatch", "src")):
            for f in fs:
                if f.endswith(".rs"):
                    src += read(os.path.join(dp, f))
        cmds = re.findall(r"`klatch ((?:[a-z-]+)(?: [a-z-]+)?)", section())
        self.assertGreater(len(cmds), 3)
        for c in cmds:
            for word in c.split():
                if word.startswith("-"):
                    continue
                self.assertTrue(re.search(r'"%s"|\b%s\b' % (word, word), src), f"`klatch {c}`: {word} not in the CLI source")

    def test_cited_files_exist(self):
        for p in set(re.findall(r"`((?:[A-Za-z_./-]+/)?[A-Za-z_.-]+\.(?:md|sh|py))`", section())):
            self.assertTrue(os.path.exists(os.path.join(ROOT, p)) or os.path.exists(os.path.join(HERE, p)), p)

    def test_a_gumloop_mention_in_orchestrators_reads_not_run_and_desk_research(self):
        text = read(ORCH)
        if "Gumloop" not in text:
            return
        m = re.search(r"(?ms)^## Gumloop\n(.*?)(?=^## |\Z)", text)
        self.assertIsNotNone(m, "Gumloop is mentioned without its own section")
        self.assertRegex(m.group(1), r"(?m)^Status: not run\b")
        self.assertRegex(m.group(1).lower(), r"vendor.*desk research|desk research.*vendor")


if __name__ == "__main__":
    unittest.main()
