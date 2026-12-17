"""The report shows, per scenario and arm, which runs had a stalled watch loop (#2964). Display only: nothing is excluded
or re-scored. A record without `watch_loop` is unknown, not free of stalls. Fake records, no model, no spend."""
import unittest

from helpers import make_record
import report


def rec(arm, run, stalls=None, **kw):
    r = make_record(arm=arm, run=run, **kw)
    r.pop("watch_loop", None)
    if stalls is not None:
        r["watch_loop"] = {"max_gap_s": 1.5 if stalls else 0.1, "stalls": stalls, "stall_s": 1.0}
    return r


def records():
    return [rec("B0", "r01", 0), rec("B0", "r02", 2), rec("B0", "r03"), rec("B0", "r04", 1, valid=False),
            rec("K2", "r01"), rec("K2", "r02"), rec("K3", "r01", 0), rec("K3", "r02", 0)]


def section(md):
    return md.split("Watch loop stalls", 1)[1].split("\n\nTests,", 1)[0]


def row(md, arm):
    return [c.strip() for c in next(ln for ln in section(md).splitlines() if ln.startswith("| %s |" % arm)).split("|")[1:-1]]


class WatchStallInReport(unittest.TestCase):
    def setUp(self):
        self.a = report.analyse(records(), resamples=50)
        self.md = report.render_markdown(self.a)
        self.arms = self.a["scenarios"]["trivial"]["arms"]
        self.ids = [r["run_id"] for r in records()]

    def test_cell_names_stalled_runs_invalid_ones_too_and_unknown_runs(self):
        w = self.arms["B0"]["watch_loop"]
        self.assertEqual(w, {"runs": 4, "stalled": [self.ids[1], self.ids[3]],
                             "unknown": [self.ids[2]]})

    def test_table_counts_and_names_the_stalled_runs(self):
        self.assertEqual(row(self.md, "B0"), ["B0", "4", "2 of 3 recorded", "1",
                                              "%s, %s" % (self.ids[1], self.ids[3])])

    def test_runs_without_the_field_read_as_unknown(self):
        self.assertEqual(row(self.md, "K2"), ["K2", "2", "unknown", "2", "unknown"])

    def test_all_recorded_and_none_stalled(self):
        self.assertEqual(row(self.md, "K3"), ["K3", "2", "0 of 2 recorded", "0", "none"])

    def test_a_malformed_field_is_unknown(self):
        for bad in (None, {}, {"stalls": None}, {"stalls": "0"}, 3):
            r = rec("B0", "r01")
            r["watch_loop"] = bad
            w = report.analyse([r], resamples=50)["scenarios"]["trivial"]["arms"]["B0"]["watch_loop"]
            self.assertEqual(w["unknown"], [r["run_id"]], bad)

    def test_the_flag_changes_no_score_or_test(self):
        plain = records()
        for r in plain:
            r.pop("watch_loop", None)
        b = report.analyse(plain, resamples=50)
        strip = lambda a: (a["scenarios"]["trivial"]["tests"], a["invalid_runs"],
                           {k: {n: v for n, v in c.items() if n != "watch_loop"}
                            for k, c in a["scenarios"]["trivial"]["arms"].items()})
        self.assertEqual(strip(self.a), strip(b))


if __name__ == "__main__":
    unittest.main()
