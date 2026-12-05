"""The arm-stripped review packet and its leak test, with planted markers (#1465). Fake diffs only."""
import json
import os
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import blind
import pair

ARMS = ["with-klatch", "without-klatch"]
PLANTS = ["with-klatch", "without-klatch", "alee/1465-zz-branch", "member-oak", "member-elm", "PLANT-ROOM-7"]

DIFF = """diff --git a/docs/guide.md b/docs/guide.md
index 111..222 100644
--- a/docs/guide.md
+++ b/docs/guide.md
@@ -1,2 +1,3 @@
 Intro
+Written on branch alee/1465-zz-branch by member-oak (arm with-klatch).
 Outro
diff --git a/.klatch/room.log b/.klatch/room.log
new file mode 100644
--- /dev/null
+++ b/.klatch/room.log
@@ -0,0 +1 @@
+PLANT-ROOM-7 member-elm said hello
diff --git a/.claude/settings.json b/.claude/settings.json
--- a/.claude/settings.json
+++ b/.claude/settings.json
@@ -0,0 +1 @@
+{"hooks": "klatch"}
diff --git a/tests/test_guide.py b/tests/test_guide.py
--- a/tests/test_guide.py
+++ b/tests/test_guide.py
@@ -0,0 +1 @@
+# written by WITHOUT-KLATCH arm
"""

BODY = """Explain the guide.

room: member-oak claimed docs/guide.md PLANT-ROOM-7
[room lobby] member-elm: done
klatch say lobby "finished"

Co-Authored-By: Claude <noreply@anthropic.com>
Signed-off-by: member-oak <oak@example.test>
"""


def change(ticket=9001, arm="with-klatch", **kw):
    c = {"ticket": ticket, "arm": arm, "branch": "alee/1465-zz-branch", "members": ["member-oak", "member-elm"],
         "commits": [{"subject": "Document the guide (%s)" % arm, "body": BODY},
                     {"subject": "Fix typo on alee/1465-zz-branch", "body": ""}],
         "diff": DIFF}
    c.update(kw)
    return c


class Pieces(unittest.TestCase):
    def test_redact_is_case_insensitive_and_covers_substrings(self):
        out = blind.redact("A With-Klatch b WITHOUT-KLATCH-x", ["with-klatch", "without-klatch"])
        self.assertEqual(blind.leaks(out, ["with-klatch", "without-klatch"]), [])
        self.assertIn("A ", out)
        self.assertIn(blind.REMOVED, out)

    def test_redact_longest_marker_first(self):
        out = blind.redact("without-klatch", ["klatch", "without-klatch"])
        self.assertEqual(out.count(blind.REMOVED), 1)

    def test_trailers_are_removed_whatever_the_key(self):
        msg = "Subject line\n\nBody text.\n\nCo-Authored-By: X <x@e>\nReviewed-by: Y <y@e>\nSigned-off-by: Z <z@e>\n"
        out = blind.strip_trailers(msg)
        self.assertEqual(out.strip(), "Subject line\n\nBody text.")

    def test_generated_with_line_is_removed(self):
        out = blind.strip_trailers("Fix\n\n\U0001F916 Generated with [Claude Code](https://claude.com/claude-code)\n")
        self.assertEqual(out.strip(), "Fix")

    def test_prose_with_a_colon_is_not_a_trailer(self):
        msg = "Subject\n\nNote: this stays in the body.\n"
        self.assertIn("Note: this stays", blind.strip_trailers(msg))

    def test_room_lines_are_dropped_from_a_message(self):
        out = blind.strip_room_lines(BODY)
        self.assertNotIn("claimed docs", out)
        self.assertNotIn("[room lobby]", out)
        self.assertNotIn("klatch say", out)
        self.assertIn("Explain the guide.", out)

    def test_trace_files_are_dropped_from_a_diff(self):
        out = blind.drop_trace_files(DIFF, blind.DEFAULT_TRACE_PATHS)
        self.assertNotIn(".klatch/room.log", out)
        self.assertNotIn(".claude/settings.json", out)
        self.assertIn("docs/guide.md", out)
        self.assertIn("tests/test_guide.py", out)

    def test_diff_with_only_trace_files_becomes_empty(self):
        d = "diff --git a/.klatch/x b/.klatch/x\n--- a/.klatch/x\n+++ b/.klatch/x\n@@ -0,0 +1 @@\n+x\n"
        self.assertEqual(blind.drop_trace_files(d, blind.DEFAULT_TRACE_PATHS).strip(), "")

    def test_leaks_names_each_marker_found(self):
        self.assertEqual(sorted(blind.leaks("a Member-Oak b PLANT-ROOM-7", PLANTS)), ["PLANT-ROOM-7", "member-oak"])
        self.assertEqual(blind.leaks("clean text", PLANTS), [])


class Packet(unittest.TestCase):
    def test_packet_contains_no_planted_marker(self):
        text = blind.blind_change(change(), PLANTS)
        self.assertEqual(blind.leaks(text, PLANTS), [])
        self.assertNotIn("Co-Authored-By", text)
        self.assertNotIn("Signed-off-by", text)
        self.assertNotIn(".klatch/", text)
        self.assertNotIn(".claude/", text)

    def test_packet_keeps_the_reviewable_change(self):
        text = blind.blind_change(change(), PLANTS)
        self.assertIn("docs/guide.md", text)
        self.assertIn("tests/test_guide.py", text)
        self.assertIn("Explain the guide.", text)
        self.assertIn("Document the guide", text)

    def test_a_marker_that_cannot_be_removed_is_refused(self):
        # a marker that occurs inside the removal token would survive redaction
        with self.assertRaises(blind.BlindError):
            blind.blind_change(change(), [blind.REMOVED])

    def test_empty_marker_is_refused(self):
        with self.assertRaises(blind.BlindError):
            blind.blind_change(change(), ["with-klatch", ""])

    def test_arm_word_in_a_file_path_is_removed_too(self):
        d = ("diff --git a/docs/with-klatch.md b/docs/with-klatch.md\n--- a/docs/with-klatch.md\n"
             "+++ b/docs/with-klatch.md\n@@ -0,0 +1 @@\n+x\n")
        text = blind.blind_change(change(diff=d), PLANTS)
        self.assertEqual(blind.leaks(text, PLANTS), [])


def planned(seed=1):
    tickets = [{"number": 9001, "files": 1, "lines": 10}, {"number": 9002, "files": 1, "lines": 11},
               {"number": 9003, "files": 2, "lines": 40}, {"number": 9004, "files": 2, "lines": 42}]
    return pair.make_plan(tickets, seed=seed, arms=ARMS)


def changes_for(plan):
    out = []
    for p in plan["pairs"]:
        for t in p["tickets"]:
            out.append(change(ticket=t["number"], arm=t["arm"]))
    return out


class Build(unittest.TestCase):
    def build(self, d, seed=2, plan=None, changes=None):
        plan = plan or planned()
        out, key = os.path.join(d, "packets"), os.path.join(d, "key.json")
        blind.build_packets(changes or changes_for(plan), plan, "deadbeef", seed, out, key, extra_markers=PLANTS)
        return out, key

    def test_no_file_of_the_packet_dir_leaks_and_the_key_is_elsewhere(self):
        with tempfile.TemporaryDirectory() as d:
            out, key = self.build(d)
            names = sorted(os.listdir(out))
            self.assertEqual(len(names), 4)
            for n in names:
                self.assertEqual(blind.leaks(open(os.path.join(out, n)).read(), PLANTS), [], n)
                self.assertEqual(blind.leaks(n, ARMS + ["9001", "9002", "9003", "9004"]), [], n)
            self.assertTrue(os.path.isfile(key))
            self.assertFalse(key.startswith(out))

    def test_ticket_numbers_do_not_appear_in_the_packet(self):
        with tempfile.TemporaryDirectory() as d:
            out, _ = self.build(d)
            self.assertTrue(os.listdir(out))
            for n in os.listdir(out):
                text = open(os.path.join(out, n)).read()
                for t in ("9001", "9002", "9003", "9004"):
                    self.assertNotIn(t, text)

    def test_key_maps_each_packet_to_ticket_and_arm_and_records_seed_and_plan(self):
        plan = planned()
        with tempfile.TemporaryDirectory() as d:
            out, keyp = self.build(d, seed=2, plan=plan)
            key = json.load(open(keyp))
            self.assertEqual((key["seed"], key["plan_sha256"]), (2, "deadbeef"))
            self.assertEqual(sorted(key["packets"]), sorted(f[:-3] for f in os.listdir(out)))
            want = {t["number"]: t["arm"] for p in plan["pairs"] for t in p["tickets"]}
            got = {v["ticket"]: v["arm"] for v in key["packets"].values()}
            self.assertEqual(got, want)

    def test_packet_order_is_seeded_and_not_the_ticket_order(self):
        orders = set()
        for seed in range(10):
            with tempfile.TemporaryDirectory() as d:
                _, keyp = self.build(d, seed=seed)
                key = json.load(open(keyp))["packets"]
                orders.add(tuple(key[k]["ticket"] for k in sorted(key)))
        self.assertGreater(len(orders), 1)
        with tempfile.TemporaryDirectory() as d1, tempfile.TemporaryDirectory() as d2:
            a, b = self.build(d1, seed=4)[1], self.build(d2, seed=4)[1]
            self.assertEqual(json.load(open(a)), json.load(open(b)))

    def test_change_with_the_wrong_arm_for_its_ticket_is_refused(self):
        plan = planned()
        ch = changes_for(plan)
        ch[0]["arm"] = [a for a in ARMS if a != ch[0]["arm"]][0]
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(blind.BlindError):
                self.build(d, plan=plan, changes=ch)

    def test_change_for_an_unplanned_ticket_is_refused(self):
        plan = planned()
        ch = changes_for(plan) + [change(ticket=1)]
        with tempfile.TemporaryDirectory() as d:
            with self.assertRaises(blind.BlindError):
                self.build(d, plan=plan, changes=ch)

    def test_refuses_to_overwrite_existing_packets_or_key(self):
        with tempfile.TemporaryDirectory() as d:
            self.build(d)
            with self.assertRaises(blind.BlindError):
                self.build(d)

    def test_key_inside_the_packet_dir_is_refused(self):
        plan = planned()
        with tempfile.TemporaryDirectory() as d:
            out = os.path.join(d, "packets")
            with self.assertRaises(blind.BlindError):
                blind.build_packets(changes_for(plan), plan, "x", 1, out, os.path.join(out, "key.json"))

    def test_arm_names_of_the_plan_are_always_markers(self):
        plan = planned()
        ch = changes_for(plan)
        with tempfile.TemporaryDirectory() as d:
            out, key = os.path.join(d, "p"), os.path.join(d, "k.json")
            blind.build_packets(ch, plan, "x", 1, out, key)  # no extra markers given
            self.assertTrue(os.listdir(out))
            for n in os.listdir(out):
                self.assertEqual(blind.leaks(open(os.path.join(out, n)).read(), ARMS), [], n)


class Cli(unittest.TestCase):
    def test_cli_builds_from_a_directory_of_changes_and_a_plan_file(self):
        plan = planned()
        with tempfile.TemporaryDirectory() as d:
            planp = os.path.join(d, "plan.json")
            digest = pair.write_plan(plan, planp)
            cdir = os.path.join(d, "changes")
            os.mkdir(cdir)
            for c in changes_for(plan):
                with open(os.path.join(cdir, "%d.json" % c["ticket"]), "w") as f:
                    json.dump(c, f)
            out, key = os.path.join(d, "packets"), os.path.join(d, "key.json")
            args = ["build", "--plan", planp, "--changes", cdir, "--seed", "3", "--out", out, "--key", key]
            self.assertEqual(blind.main(args), 0)
            with open(key) as f:
                self.assertEqual(json.load(f)["plan_sha256"], digest)
            self.assertEqual(blind.main(args), 2)  # nothing is overwritten


if __name__ == "__main__":
    unittest.main()
