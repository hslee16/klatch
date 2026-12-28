"""The report says what share of the results of real drivers ran their canaries in the same session (#3073). No model."""
import unittest

from helpers import make_record
import report


def real(run, canaries=None, valid=True):
    rec = make_record(run=run, valid=valid)
    rec["billing"] = {"mode": "api", "cost_basis": "billed"}
    if canaries is not None:
        rec["canaries"] = canaries
    return rec


class CanaryShare(unittest.TestCase):
    def test_real_runs_without_passing_canaries_are_counted(self):
        a = report.analyse([real("r01", {"ok": True}), real("r02"), real("r03", {"ok": False}, valid=False),
                            make_record(run="r04")], resamples=10)
        self.assertEqual(a["canaries"], {"real_runs": 3, "ran": 1})
        md = report.render_markdown(a)
        self.assertIn("Canaries: 1 of 3 real-driver runs ran them in the same session (target: all).", md)

    def test_fake_runs_alone_say_nothing(self):
        a = report.analyse([make_record(run="r01")], resamples=10)
        self.assertNotIn("canaries", a)
        self.assertNotIn("Canaries:", report.render_markdown(a))


if __name__ == "__main__":
    unittest.main()
