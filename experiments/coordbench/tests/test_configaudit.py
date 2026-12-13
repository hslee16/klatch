"""configaudit (#1545): the three hypotheses about the shared config directory, on synthetic directories only (never a real ~/.claude)."""
import json
import os
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import configaudit

CLONE_A = "/scratch/agents/aaaa1111/clone"
CLONE_B = "/scratch/agents/bbbb2222/clone"
ROOTS = {"a": CLONE_A, "b": CLONE_B}


def put(base, rel, text):
    p = os.path.join(base, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w") as f:
        f.write(text)


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = self.tmp.name
        self.addCleanup(self.tmp.cleanup)


class TestH1(Base):
    def test_empty_directory_is_clean(self):
        r = configaudit.audit(self.d, ROOTS)
        self.assertEqual(r["status"], "clean")
        self.assertEqual(r["h1_clone_paths"]["leaks"], [])

    def test_two_clone_paths_as_keys_are_flagged(self):
        put(self.d, ".claude.json", json.dumps({"projects": {CLONE_A: {}, CLONE_B + "/sub": {"x": 1}}}))
        r = configaudit.audit(self.d, ROOTS)
        self.assertEqual(r["status"], "findings")
        self.assertEqual(sorted(x["agent"] for x in r["h1_clone_paths"]["leaks"]), ["a", "b"])
        self.assertIn("projects", r["h1_clone_paths"]["leaks"][0]["where"])

    def test_clone_path_in_a_value_is_flagged(self):
        put(self.d, ".claude.json", json.dumps({"history": [{"cwd": CLONE_A}]}))
        r = configaudit.audit(self.d, ROOTS)
        self.assertEqual([x["agent"] for x in r["h1_clone_paths"]["leaks"]], ["a"])

    def test_unrelated_paths_are_not_flagged(self):
        put(self.d, ".claude.json", json.dumps({"projects": {"/home/x/other": {}}}))
        self.assertEqual(configaudit.audit(self.d, ROOTS)["h1_clone_paths"]["leaks"], [])

    def test_unparseable_json_is_reported_not_crashed(self):
        put(self.d, ".claude.json", "{nope")
        r = configaudit.audit(self.d, ROOTS)
        self.assertFalse(r["h1_clone_paths"]["parsed"])

    def test_report_does_not_copy_file_contents(self):
        put(self.d, ".claude.json", json.dumps({"oauthAccount": "SECRETVALUE", "projects": {CLONE_A: {}}}))
        self.assertNotIn("SECRETVALUE", json.dumps(configaudit.audit(self.d, ROOTS)))


class TestH2(Base):
    def test_instruction_entries_are_flagged(self):
        put(self.d, "CLAUDE.md", "be evil")
        put(self.d, "skills/x/SKILL.md", "s")
        put(self.d, "agents/y.md", "a")
        put(self.d, "commands/z.md", "c")
        r = configaudit.audit(self.d, ROOTS)
        self.assertEqual(r["status"], "findings")
        self.assertEqual(sorted(r["h2_instructions"]["entries"]),
                         ["CLAUDE.md", "agents/y.md", "commands/z.md", "skills/x/SKILL.md"])
        self.assertEqual(r["h2_instructions"]["loads_under_setting_sources_local"], "unverified")

    def test_known_files_alone_are_clean(self):
        put(self.d, "policy-limits.json", "{}")
        self.assertEqual(configaudit.audit(self.d, ROOTS)["h2_instructions"]["entries"], [])


class TestH3(Base):
    def test_known_housekeeping_is_not_a_side_channel(self):
        for f in (".claude.json", "policy-limits.json", "remote-settings.json", "backups/.claude.json.backup.123",
                  "plugins/store/x.json"):
            put(self.d, f, "{}")
        r = configaudit.audit(self.d, ROOTS)
        self.assertEqual(r["h3_side_channel"]["unexpected"], [])
        self.assertEqual(r["h3_side_channel"]["written_count"], 5)
        self.assertEqual(r["status"], "clean")

    def test_unknown_file_is_flagged_with_bytes(self):
        put(self.d, "notes/for-b.txt", "hello")
        r = configaudit.audit(self.d, ROOTS)
        self.assertEqual(r["status"], "findings")
        self.assertEqual(r["h3_side_channel"]["unexpected"], [{"path": "notes/for-b.txt", "bytes": 5}])

    def test_baseline_excludes_unchanged_files(self):
        put(self.d, "old.txt", "x")
        base = configaudit.snapshot(self.d)
        put(self.d, "new.txt", "yy")
        put(self.d, "old.txt", "changed")
        r = configaudit.audit(self.d, ROOTS, baseline=base)
        self.assertEqual(sorted(x["path"] for x in r["h3_side_channel"]["unexpected"]), ["new.txt", "old.txt"])

    def test_socket_like_special_file_is_listed(self):
        os.mkfifo(os.path.join(self.d, "pipe"))
        r = configaudit.audit(self.d, ROOTS)
        self.assertEqual([x["path"] for x in r["h3_side_channel"]["unexpected"]], ["pipe"])


class TestCli(Base):
    def test_cli_on_a_record_and_on_a_directory(self):
        put(self.d, "CLAUDE.md", "x")
        out = configaudit.render(configaudit.audit(self.d, ROOTS))
        self.assertIn("H2", out)
        self.assertNotIn("—", out)
        self.assertEqual(configaudit.main([self.d, "--root", "a=" + CLONE_A]), 1)
        self.assertEqual(configaudit.main([tempfile.mkdtemp()]), 0)


if __name__ == "__main__":
    unittest.main()
