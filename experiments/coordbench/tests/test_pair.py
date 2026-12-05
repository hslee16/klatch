"""Matched ticket pairs and the seeded arm assignment (#1465). Fixtures are fake tickets only."""
import json
import os
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import pair


def fake_tickets(n=8):
    # sizes chosen so the matched pairs are unambiguous: (10,12), (30,33), (60,65), (120,125)
    sizes = [(1, 12), (1, 10), (2, 33), (2, 30), (3, 65), (3, 60), (4, 125), (4, 120)][:n]
    return [{"number": 9000 + i, "files": f, "lines": l} for i, (f, l) in enumerate(sizes)]


class Pairing(unittest.TestCase):
    def test_pairs_are_neighbours_in_size(self):
        pairs = pair.make_pairs(fake_tickets())
        self.assertEqual(len(pairs), 4)
        got = sorted(sorted(t["lines"] for t in p) for p in pairs)
        self.assertEqual(got, [[10, 12], [30, 33], [60, 65], [120, 125]])

    def test_every_ticket_is_in_exactly_one_pair(self):
        pairs = pair.make_pairs(fake_tickets(6))
        numbers = sorted(t["number"] for p in pairs for t in p)
        self.assertEqual(numbers, sorted(t["number"] for t in fake_tickets(6)))

    def test_input_order_does_not_change_the_pairs(self):
        a = pair.make_pairs(fake_tickets())
        b = pair.make_pairs(list(reversed(fake_tickets())))
        self.assertEqual(a, b)

    def test_odd_count_is_refused(self):
        with self.assertRaises(pair.PairError):
            pair.make_pairs(fake_tickets(7))

    def test_duplicate_number_is_refused(self):
        t = fake_tickets(4)
        t[1]["number"] = t[0]["number"]
        with self.assertRaises(pair.PairError):
            pair.make_pairs(t)

    def test_bad_size_is_refused(self):
        for bad in (0, -3, "7", None, True, 2.5):
            t = fake_tickets(4)
            t[0]["lines"] = bad
            with self.assertRaises(pair.PairError, msg=repr(bad)):
                pair.make_pairs(t)


class Assignment(unittest.TestCase):
    def test_each_pair_has_one_ticket_in_each_arm(self):
        plan = pair.make_plan(fake_tickets(), seed=7)
        self.assertEqual(len(plan["pairs"]), 4)
        for p in plan["pairs"]:
            self.assertEqual(sorted(t["arm"] for t in p["tickets"]), sorted(plan["arms"]))

    def test_same_seed_same_plan(self):
        self.assertEqual(pair.make_plan(fake_tickets(), seed=3), pair.make_plan(fake_tickets(), seed=3))

    def test_some_seed_changes_the_assignment(self):
        seen = {json.dumps(pair.make_plan(fake_tickets(), seed=s)["pairs"], sort_keys=True) for s in range(12)}
        self.assertGreater(len(seen), 1)

    def test_assignment_is_not_a_function_of_size_order(self):
        # over many seeds both arms get the smaller ticket of the first pair
        firsts = set()
        for s in range(30):
            p = pair.make_plan(fake_tickets(), seed=s)["pairs"][0]["tickets"]
            small = min(p, key=lambda t: t["lines"])
            firsts.add(small["arm"])
        self.assertEqual(len(firsts), 2)

    def test_seed_is_recorded_and_required(self):
        self.assertEqual(pair.make_plan(fake_tickets(), seed=41)["seed"], 41)
        for bad in (None, "x", 1.5, True):
            with self.assertRaises(pair.PairError, msg=repr(bad)):
                pair.make_plan(fake_tickets(), seed=bad)

    def test_plan_records_sizes_and_the_gap_of_each_pair(self):
        plan = pair.make_plan(fake_tickets(), seed=1)
        gaps = sorted(p["gap"]["lines"] for p in plan["pairs"])
        self.assertEqual(gaps, [2, 3, 5, 5])
        self.assertTrue(all("files" in t and "lines" in t for p in plan["pairs"] for t in p["tickets"]))

    def test_arms_must_be_two_distinct_names(self):
        for arms in (["a"], ["a", "a"], ["a", "b", "c"], ["a", ""]):
            with self.assertRaises(pair.PairError, msg=repr(arms)):
                pair.make_plan(fake_tickets(), seed=1, arms=arms)

    def test_check_plan_rejects_a_split_pair(self):
        plan = pair.make_plan(fake_tickets(), seed=1)
        plan["pairs"][0]["tickets"][1]["arm"] = plan["pairs"][0]["tickets"][0]["arm"]
        with self.assertRaises(pair.PairError):
            pair.check_plan(plan)

    def test_check_plan_accepts_a_made_plan(self):
        pair.check_plan(pair.make_plan(fake_tickets(), seed=1))


class WritingThePlan(unittest.TestCase):
    def test_plan_file_is_written_once_and_hashed(self):
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "plan.json")
            plan = pair.make_plan(fake_tickets(), seed=5)
            digest = pair.write_plan(plan, path)
            self.assertEqual(digest, pair.plan_sha256(path))
            self.assertEqual(json.load(open(path)), plan)
            with self.assertRaises(pair.PairError):
                pair.write_plan(plan, path)  # never rewritten once it exists
            self.assertEqual(digest, pair.plan_sha256(path))

    def test_cli_makes_the_file_and_refuses_a_second_run(self):
        with tempfile.TemporaryDirectory() as d:
            src, out = os.path.join(d, "t.json"), os.path.join(d, "plan.json")
            json.dump(fake_tickets(), open(src, "w"))
            self.assertEqual(pair.main(["plan", src, "--seed", "9", "--out", out]), 0)
            self.assertEqual(json.load(open(out))["seed"], 9)
            self.assertNotEqual(pair.main(["plan", src, "--seed", "9", "--out", out]), 0)

    def test_cli_requires_a_seed(self):
        with tempfile.TemporaryDirectory() as d:
            src = os.path.join(d, "t.json")
            json.dump(fake_tickets(), open(src, "w"))
            with self.assertRaises(SystemExit):
                pair.main(["plan", src, "--out", os.path.join(d, "p.json")])


if __name__ == "__main__":
    unittest.main()
