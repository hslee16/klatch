"""#2985: Claude Code writes the deny paths into the agent's context, so the settings must not name another agent's directory
(or the random log directory). One rule over the agents root replaces the list of names: a directory there is another agent's
when its first character is not the agent's own. What Claude Code does with the rule was measured against a local stub API
(design/items/2985-coordbench-peer-rules.md); these tests pin the rule that was measured. Nothing here starts claude."""
import fnmatch
import json
import os
import re
import shutil
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import isolation
from test_b1_config_dir import Stub

NAMES = tuple("abcdefghijklmnop") + ("integrator", "supervisor")  # the largest S7 size and both roles


def denies(settings, tool, path):
    """True when a `tool(//pattern)` deny rule matches `path` or a directory above it; `*` and classes do not cross `/`."""
    parts = path.lstrip("/").split("/")
    for rule in settings["permissions"]["deny"]:
        m = re.match(r"%s\(//(.*)\)$" % tool, rule)
        if not m:
            continue
        pat = m.group(1)[:-3] if m.group(1).endswith("/**") else m.group(1)
        pats = pat.split("/")
        if len(parts) >= len(pats) and all(fnmatch.fnmatchcase(x, p) for x, p in zip(parts, pats)):
            return True
    return False


class PeerRules(unittest.TestCase):
    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="coordbench-peer-"))
        self.addCleanup(lambda: shutil.rmtree(self.tmp, ignore_errors=True))

    def run_of(self, arm, names=("a", "b", "c")):
        base = tempfile.mkdtemp(dir=self.tmp)
        os.makedirs(os.path.join(base, "scratch"))
        os.makedirs(os.path.join(base, "logs", "run"))
        st = Stub(os.path.join(base, "scratch"), arm, names)
        st.shared_config()
        st.log_dir = os.path.join(base, "logs", "9f8e7d6c5b4a3210")
        os.makedirs(st.log_dir)
        return st

    def settings(self, st, name):
        return isolation.sandbox_settings(st.iso_for(name))

    def test_no_setting_names_another_agents_directory_whatever_the_start_order(self):
        for arm in ("K2", "B1"):
            st = self.run_of(arm)
            for name in ("a", "b", "c"):
                text = json.dumps(self.settings(st, name))
                for other, d in st.agent_dirs.items():
                    if other != name:
                        self.assertNotIn(os.path.basename(d)[1:], text, "%s is told %s's directory (%s)" % (name, other, arm))

    def test_the_random_log_directory_is_not_named_when_the_directory_above_it_is_denied(self):
        st = self.run_of("K2")
        s = self.settings(st, "a")
        self.assertNotIn(os.path.basename(st.log_dir), json.dumps(s))
        self.assertTrue(denies(s, "Read", os.path.join(st.log_dir, "x.log")))
        self.assertIn(isolation._slash(os.path.dirname(st.log_dir)), s["sandbox"]["filesystem"]["denyRead"])

    def test_every_other_agent_is_denied_also_one_made_after_the_settings_and_the_agents_own_is_not(self):
        for arm in ("K2", "B1"):
            st = self.run_of(arm, NAMES[:-1])
            s = self.settings(st, "a")
            late = st.agent_dir(NAMES[-1])
            for tool in ("Read", "Edit"):
                for name, d in st.agent_dirs.items():
                    for p in (d, os.path.join(d, "clone", "f.txt")):
                        self.assertEqual(denies(s, tool, p), name != "a", "%s %s %s %s" % (arm, tool, name, p))
                self.assertTrue(denies(s, tool, os.path.join(late, "clone", "f.txt")), arm)

    def test_the_shared_config_directory_is_open_to_b1_agents_and_the_rule_leaves_each_agent_its_own(self):
        st = self.run_of("B1")
        cfg = st.shared_config()
        for name in ("a", "b", "c"):
            s = self.settings(st, name)
            for tool in ("Read", "Edit"):
                self.assertFalse(denies(s, tool, os.path.join(cfg, "sessions", "x.json")))
                for own in st.iso_for(name)["own"]:
                    self.assertFalse(denies(s, tool, os.path.join(own, "f")), own)

    def test_the_directory_names_start_with_distinct_characters_and_never_with_the_config_directorys(self):
        for _ in range(20):
            st = self.run_of("K2", NAMES)
            firsts = [os.path.basename(d)[0] for d in st.agent_dirs.values()]
            self.assertEqual(len(set(firsts)), len(NAMES))
            self.assertNotIn("c", firsts)
            for d in st.agent_dirs.values():
                self.assertRegex(os.path.basename(d), r"^[0-9a-z][0-9a-f]{16}$")

    def test_the_classes_are_written_as_ranges(self):
        # an enumerated class ([012...]) made macOS refuse the sandbox profile ("sandbox_apply: Invalid argument")
        st = self.run_of("B1")
        rules = [r for r in self.settings(st, "a")["permissions"]["deny"] if "[" in r]
        self.assertTrue(rules)
        for r in rules:
            cls = re.search(r"\[(.*?)\]", r).group(1)
            self.assertTrue(len(cls) <= 16 and "-" in cls and "!" not in cls and "^" not in cls, r)


if __name__ == "__main__":
    unittest.main()
