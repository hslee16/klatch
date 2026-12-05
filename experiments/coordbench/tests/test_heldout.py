"""Held-out scenarios (#1462, SPEC section 16): the loader, the retirement rule, the seed in the record and the leak guard.
Fake driver only; the held-out directory under test is a temporary one holding a copy of the trivial fixture, so no real
held-out scenario is needed or read."""
import json
import os
import shutil
import tempfile
import unittest

from helpers import BENCH
import heldout
from test_run_fake import Base

REPO = os.path.dirname(os.path.dirname(BENCH))


def read_json(p):
    with open(p) as f:
        return json.load(f)


def records_in(d):
    out = []
    for dd, _, names in os.walk(d):
        out += [read_json(os.path.join(dd, n)) for n in names if n.endswith(".json") and n != "suite.json"]
    return out


class HeldoutBase(Base):
    def setUp(self):
        super().setUp()
        self.hd = os.path.join(self.tmp, "heldout")
        for sub in ("fixtures", "checks", "scenarios"):
            os.makedirs(os.path.join(self.hd, sub))
        shutil.copytree(os.path.join(BENCH, "fixtures", "trivial"), os.path.join(self.hd, "fixtures", "ho-one"))
        shutil.copytree(os.path.join(BENCH, "checks", "trivial"), os.path.join(self.hd, "checks", "trivial"))
        spec_path = os.path.join(self.hd, "fixtures", "ho-one", "fixture.json")
        spec = read_json(spec_path)
        spec["name"] = "ho-one"
        with open(spec_path, "w") as f:
            json.dump(spec, f)
        self.write_retired([])

    def write_retired(self, items):
        with open(os.path.join(self.hd, "retired.json"), "w") as f:
            json.dump(items, f)

    def hargv(self, suite="release-0.3.0", fixture=None, heldout="ho-one", **kw):
        a = self.argv(**kw)
        i = a.index("--fixture")
        del a[i:i + 2]
        a[a.index("--suite-id") + 1] = suite
        a += ["--heldout-dir", self.hd]
        if fixture:
            a += ["--fixture", fixture]
        if heldout:
            a += ["--heldout", heldout]
        return a


class Refusals(HeldoutBase):
    def refused(self, argv, text):
        code, _, err = self.go(argv + ["--dry-run"])
        self.assertEqual(code, 2, err)
        self.assertIn(text, err)

    def test_release_suite_is_accepted(self):
        code, _, err = self.go(self.hargv() + ["--dry-run"])
        self.assertEqual(code, 0, err)

    def test_epic_suite_is_refused(self):
        self.refused(self.hargv(suite="epic-1400"), "release")

    def test_m0_and_quick_suites_are_refused(self):
        for s in ("m0", "m0-try", "quick-1", "release", "release-"):
            self.refused(self.hargv(suite=s), "release")

    def test_tuning_run_of_a_heldout_scenario_is_refused(self):
        self.refused(self.hargv(heldout=None, fixture="ho-one"), "held-out")

    def test_tuning_run_pointed_at_the_heldout_fixtures_dir_is_refused(self):
        argv = self.hargv(heldout=None, fixture="ho-one", fixtures_dir=os.path.join(self.hd, "fixtures"))
        self.refused(argv, "held-out")

    def test_heldout_with_fixture_is_refused(self):
        self.refused(self.hargv(fixture="trivial"), "not both")

    def test_unknown_heldout_name_is_refused(self):
        self.refused(self.hargv(heldout="nope"), "no held-out scenario")

    def test_a_dev_scenario_is_not_heldout(self):
        self.refused(self.hargv(heldout="trivial"), "no held-out scenario")

    def test_retired_scenario_cannot_be_heldout_again(self):
        self.write_retired([{"scenario": "ho-one", "retired_on": "2026-12-05", "reason": "inspected in detail"}])
        self.refused(self.hargv(), "retired")

    def test_neither_fixture_nor_heldout_is_refused(self):
        self.refused(self.hargv(heldout=None), "--fixture or --heldout")


class Retirement(HeldoutBase):
    def test_retire_records_and_blocks(self):
        heldout.retire(self.hd, "ho-one", "looked at in detail", "2026-12-05")
        self.assertEqual(heldout.retired_ids(self.hd), {"ho-one"})
        self.assertIn("retired", heldout.name_problem(self.hd, "ho-one"))

    def test_retire_needs_a_reason_and_a_known_scenario_and_is_not_repeated(self):
        with self.assertRaises(heldout.HeldoutError):
            heldout.retire(self.hd, "ho-one", "", "2026-12-05")
        with self.assertRaises(heldout.HeldoutError):
            heldout.retire(self.hd, "nope", "why", "2026-12-05")
        heldout.retire(self.hd, "ho-one", "why", "2026-12-05")
        with self.assertRaises(heldout.HeldoutError):
            heldout.retire(self.hd, "ho-one", "again", "2026-12-06")


class Record(HeldoutBase):
    def test_record_has_flag_and_the_given_seed(self):
        code, _, err = self.go(self.hargv(seed=4242))
        self.assertEqual(code, 0, err)
        recs = records_in(os.path.join(self.results, "release-0.3.0"))
        self.assertEqual(len(recs), 1)
        self.assertIs(recs[0]["heldout"], True)
        self.assertEqual(recs[0]["seed"], 4242 + 1)  # the run seed is the suite seed plus the block number

    def test_seed_is_drawn_at_run_time_when_not_given(self):
        a = self.hargv()
        i = a.index("--seed")
        del a[i:i + 2]
        seeds = set()
        for n in range(2):
            d = os.path.join(self.tmp, "r%d" % n)
            code, _, err = self.go(a + ["--results-dir", d])
            self.assertEqual(code, 0, err)
            rec = records_in(d)[0]
            self.assertIsInstance(rec["seed"], int)
            self.assertIs(rec["heldout"], True)
            seeds.add(rec["seed"])
        self.assertEqual(len(seeds), 2, "two runs drew the same seed")

    def test_suite_meta_says_heldout_and_seed(self):
        self.go(self.hargv(seed=77))
        meta = read_json(os.path.join(self.results, "release-0.3.0", "suite.json"))
        self.assertIs(meta["heldout"], True)
        self.assertEqual(meta["seed"], 77)

    def test_a_dev_run_records_heldout_false(self):
        code, _, err = self.go(self.argv())
        self.assertEqual(code, 0, err)
        self.assertIs(self.records()[0]["heldout"], False)


class Leaks(unittest.TestCase):
    def test_scanner_finds_an_id_in_a_file(self):
        d = tempfile.mkdtemp(prefix="leaks-")
        self.addCleanup(lambda: shutil.rmtree(d, ignore_errors=True))
        with open(os.path.join(d, "a.md"), "w") as f:
            f.write("tune against ho-secret-7 please\n")
        with open(os.path.join(d, "b.md"), "w") as f:
            f.write("nothing here\n")
        hits = heldout.leaks([d], ["ho-secret-7", "other"])
        self.assertEqual([(os.path.basename(p), i) for p, i in hits], [("a.md", "ho-secret-7")])

    def test_no_file_under_proto_or_design_names_a_heldout_scenario(self):
        ids = heldout.all_ids(os.path.join(BENCH, "heldout"))
        hits = heldout.leaks([os.path.join(REPO, "proto"), os.path.join(REPO, "design")], ids)
        self.assertEqual(hits, [])

    def test_the_real_heldout_directory_has_the_scaffold(self):
        hd = os.path.join(BENCH, "heldout")
        self.assertTrue(os.path.isfile(os.path.join(hd, "README.md")))
        self.assertEqual(heldout.retired_ids(hd), set())


if __name__ == "__main__":
    unittest.main()
