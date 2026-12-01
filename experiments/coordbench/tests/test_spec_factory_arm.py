"""SPEC section 14, the factory arm for Orchestrator.inc (#1664): the design must name every item the ticket asks for.

This is a document test. It runs no agent and spends nothing; it fails when the section or the design item loses a
decision that the owner made on 2026-11-26 or an item that must be pre-registered before any paid run."""
import os
import re
import unittest

from helpers import BENCH  # noqa: F401

SPEC_PATH = os.path.join(BENCH, "SPEC.md")
ITEM_PATH = os.path.join(os.path.dirname(os.path.dirname(BENCH)), "design", "items", "1664-factory-arm.md")
EM_DASH = chr(0x2014)


def section_14():
    text = open(SPEC_PATH, encoding="utf-8").read()
    m = re.search(r"^## 14\. .*?(?=^## \d+\. |\Z)", text, re.S | re.M)
    return m.group(0) if m else ""


class FactoryArmSpec(unittest.TestCase):
    def setUp(self):
        self.s = " ".join(section_14().split())
        self.assertTrue(self.s, "SPEC.md has no '## 14.' section")

    def has(self, *words):
        low = self.s.lower()
        for w in words:
            self.assertIn(w.lower(), low, "section 14 does not mention %r" % w)

    def test_arms(self):
        self.has("O0", "OK", "OK1", "never pooled", "B and K arms")

    def test_owner_decisions(self):
        self.has("Docker", "no host mounts", "bare local origin", "no GitHub", "claude wrapper", "pool of klatch bundles",
                 "--enforce", "ao session ls --json", "klatch anchor reap", "approval file", "notes stay in klatch",
                 "#1267", "throwaway passphrase", "run's own store", "never the human's")

    def test_driver_and_kill_switches(self):
        self.has("--init", "AO_SENTRY_DSN", "PostHog", "AO_MANAGED_HARNESS_INSTALLS=off", "LiteLLM", "user scope",
                 "private HOME", "ao session kill", "answers auth status and --version fast", "first on the daemon PATH")

    def test_scenarios_and_metrics(self):
        self.has("S1", "S2", "S3", "units completed", "hidden check", "wall time", "duplicate work", "overwrites",
                 "conflicts", "human interventions", "cost unknown", "dedicated capped key")

    def test_isolation_and_preregistration(self):
        self.has("unique port", "AO data dir", "refuses logs under /Users", "pre-registered", "arm texts", "hashes",
                 "AO commit", "agent CLI version", "klatch binary sha256", "primary metrics", "cost method",
                 "identity method")

    def test_unverified_items(self):
        self.has("hooks firing under real Claude Code", "klatch --discover through the AO process tree",
                 "hooks reaching the daemon", "real claude accepting AO flags", "TUI first-run screens",
                 "packaged build telemetry", "x86_64")

    def test_no_em_dash(self):
        self.assertNotIn(EM_DASH, self.s)

    def test_listed_in_open_questions_and_index(self):
        text = open(SPEC_PATH, encoding="utf-8").read()
        self.assertIn("#1664", text)


class DesignItem(unittest.TestCase):
    def test_fragment_shape(self):
        self.assertTrue(os.path.isfile(ITEM_PATH), "design/items/1664-factory-arm.md is missing")
        body = open(ITEM_PATH, encoding="utf-8").read()
        title, _, rest = body.partition("\n")
        self.assertIn("#1664", title)
        self.assertNotIn("**", title)
        self.assertTrue(rest.strip(), "the fragment has no body")
        self.assertNotIn(EM_DASH, body)


if __name__ == "__main__":
    unittest.main()
