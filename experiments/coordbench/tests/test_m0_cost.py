"""The M0 cost table (#1380): per-arm, per-scenario cost from the real per-run costs on record, the SPEC 8.1 estimate where none
exists. `cell` is on the Haiku 4.5 basis; `rows` and `totals` convert it (test_haiku55.py). Pure arithmetic, no model, nothing spent."""
import unittest

from helpers import BENCH  # noqa: F401
import m0_cost


class S6Count(unittest.TestCase):
    def test_s6_is_three_arms_two_variants_of_ten_which_is_sixty_runs(self):
        row = [r for r in m0_cost.rows() if r["scenario"] == "S6"][0]
        self.assertEqual(row["runs"], 3 * 10 * 2)
        self.assertEqual(m0_cost.RUNS_PER_ARM["S6"], 2 * 10)
        self.assertEqual(m0_cost.totals()["runs"], 290)


class Cells(unittest.TestCase):
    def test_real_cell_is_the_mean_of_the_recorded_runs(self):
        c = m0_cost.cell("S1", "B0")
        self.assertEqual(c["kind"], "real")
        self.assertAlmostEqual(c["per_run"], 0.7439)
        self.assertEqual(c["n_real"], 1)

    def test_s1_b1_is_derived_from_the_other_three_arms(self):
        want = sum(m0_cost.cell("S1", a)["per_run"] for a in ("B0", "K1", "K2")) / 3
        c = m0_cost.cell("S1", "B1")
        self.assertEqual(c["kind"], "derived")
        self.assertAlmostEqual(c["per_run"], want)

    def test_cells_without_a_run_use_the_spec_estimate_and_say_so(self):
        c = m0_cost.cell("S2", "K2")
        self.assertEqual(c["kind"], "estimate")
        self.assertAlmostEqual(c["per_run"], 0.6)
        self.assertEqual(m0_cost.cell("S6", "B1")["per_run"], 0.8)
        self.assertEqual(m0_cost.cell("S10", "K2")["per_run"], 0.5)

    def test_bands_bracket_the_figure(self):
        for scn, arms in m0_cost.ARMS.items():
            for arm in arms:
                c = m0_cost.cell(scn, arm)
                self.assertLess(c["low"], c["per_run"])
                self.assertGreater(c["high"], c["per_run"])


class Plan(unittest.TestCase):
    def test_run_counts_follow_section_15(self):
        runs = {r["scenario"]: r["runs"] for r in m0_cost.rows()}
        self.assertEqual(runs, {"S1": 40, "S2": 80, "S3": 40, "S4": 30, "S6": 60, "S10": 40})
        self.assertEqual(sum(runs.values()), 290)

    def test_no_s5_s7_or_s9_at_m0(self):
        self.assertEqual(sorted(m0_cost.ARMS), ["S1", "S10", "S2", "S3", "S4", "S6"])

    def test_total_is_the_sum_of_the_cells(self):
        t = m0_cost.totals()
        self.assertAlmostEqual(t["central"], sum(r["central"] for r in m0_cost.rows()))
        self.assertLess(t["low"], t["central"])
        self.assertGreater(t["high"], t["central"])

    def test_real_data_cells_are_listed_apart(self):
        none = m0_cost.cells_without_real_data()
        self.assertIn(("S2", "B0"), none)
        self.assertIn(("S1", "B1"), none)
        self.assertNotIn(("S1", "K2"), none)
        self.assertNotIn(("S4", "B1"), none)
        self.assertEqual(len(none), sum(len(a) for a in m0_cost.ARMS.values()) - 4)


class Render(unittest.TestCase):
    def test_markdown_has_no_em_dash_and_names_the_total(self):
        text = m0_cost.render()
        self.assertNotIn("—", text)
        self.assertIn("Total", text)
        self.assertIn("S10", text)


if __name__ == "__main__":
    unittest.main()
