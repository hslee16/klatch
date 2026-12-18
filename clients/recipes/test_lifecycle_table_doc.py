"""INTEGRATION.md section 12 (#3095): every flag and event the lifecycle table names exists in `klatch hook --help`, and every
consent flag of `klatch hook` is named in the section, so the table cannot drift from the command. Needs KLATCH_BIN."""
import os
import re
import subprocess
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
KLATCH_BIN = os.environ.get("KLATCH_BIN")
EVENTS = ["SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse", "Stop", "SubagentStop", "SessionEnd"]
CONSENT_FLAGS = ["--board", "--no-join", "--checkpoint", "--machine-status", "--passive-claims", "--stop-warn",
                 "--pre-edit-warn", "--pre-edit-claims", "--event"]


def section():
    with open(os.path.join(ROOT, "INTEGRATION.md")) as f:
        text = f.read()
    start = text.index("## 12. The hook command as a lifecycle surface")
    return text[start:text.index("## Where to go next")]


class LifecycleTable(unittest.TestCase):
    def test_every_event_is_in_the_table(self):
        sec = section()
        for e in EVENTS:
            self.assertIn("`%s`" % e, sec, e)

    def test_every_flag_the_section_names_is_a_real_hook_flag(self):
        if not (KLATCH_BIN and os.path.exists(KLATCH_BIN)):
            self.skipTest("KLATCH_BIN is not set")
        help_text = subprocess.run([KLATCH_BIN, "hook", "--help"], capture_output=True, text=True, timeout=60).stdout
        named = set(re.findall(r"`(--[a-z-]+)", section()))
        self.assertTrue(named)
        for flag in sorted(named):
            self.assertIn(flag, help_text, "%s is named in INTEGRATION.md section 12 but not in `klatch hook --help`" % flag)
        for flag in CONSENT_FLAGS:
            self.assertIn(flag, named, "%s is a hook flag the section should explain" % flag)

    def test_the_claims_about_the_traps_are_still_true(self):
        # the section says these two things; the first lines of the code path are pinned elsewhere, this keeps the words
        sec = section()
        self.assertIn("not from the standard input", sec)
        self.assertIn("SessionEnd", sec)


if __name__ == "__main__":
    unittest.main()
