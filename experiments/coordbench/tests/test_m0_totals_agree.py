"""The M0 totals stated in SPEC 8.1, SPEC section 12 and the m0_plan.py owner questions equal what m0_cost.py computes (#2215).

SPEC section 15 is the M0 scope (owner decision 2026-12-05). The stated figures are parsed out of the text and compared with
`m0_cost.totals()`; nothing is typed in here. A figure that drifts from the cost model fails this test. No model, nothing spent."""
import io
import contextlib
import os
import re
import unittest

from helpers import BENCH  # noqa: F401
import m0_cost
import m0_plan

SPEC = os.path.join(BENCH, "SPEC.md")
HISTORICAL = "#### Historical planning figures"
FIGURES = re.compile(r"(\d+) runs, central ([\d.]+) USD, band ([\d.]+) to ([\d.]+) USD")


def spec():
    with open(SPEC, encoding="utf-8") as f:
        return f.read()


def section_8_1_current():
    """Text of 8.1 before the historical table."""
    text = spec()
    start = text.index("### 8.1 Cost model")
    end = text.find(HISTORICAL, start)
    if end < 0:
        raise AssertionError("SPEC 8.1 has no %r subsection that labels the old table" % HISTORICAL)
    return text[start:end]


def section_12():
    text = spec()
    start = text.index("## 12. Open questions for the human")
    return text[start:text.index("\n## 13. ", start)]


def computed(model="haiku"):
    t = m0_cost.totals(model)
    return (str(t["runs"]), "%.2f" % t["central"], "%.2f" % t["low"], "%.2f" % t["high"])


class SpecStatesTheComputedTotals(unittest.TestCase):
    def test_8_1_says_it_is_superseded_by_section_15(self):
        text = section_8_1_current()
        self.assertIn("superseded", text)
        self.assertIn("section 15", text)
        self.assertIn(HISTORICAL, spec())

    def test_8_1_haiku_totals_are_the_cost_models(self):
        found = FIGURES.findall(section_8_1_current())
        self.assertTrue(found, "SPEC 8.1 states no 'N runs, central X USD, band A to B USD' line for M0")
        self.assertEqual(found[0], computed("haiku"))

    def test_8_1_sonnet_totals_are_the_cost_models(self):
        found = FIGURES.findall(section_8_1_current())
        self.assertGreaterEqual(len(found), 2, "SPEC 8.1 states no Sonnet totals line")
        self.assertEqual(found[1], computed("sonnet"))

    def test_8_1_names_where_the_numbers_come_from(self):
        text = section_8_1_current()
        self.assertIn("m0_cost.py", text)
        self.assertIn("prices.json", text)

    def test_section_12_budget_question_uses_the_same_totals(self):
        found = FIGURES.findall(section_12())
        self.assertGreaterEqual(len(found), 2, "SPEC 12 item 1 states no totals")
        self.assertEqual(found[0], computed("haiku"))
        self.assertEqual(found[1], computed("sonnet"))

    def test_the_old_planning_ranges_are_gone_outside_the_historical_table(self):
        text = spec()
        hist = text.find(HISTORICAL)
        self.assertGreaterEqual(hist, 0, "no historical subsection in SPEC 8.1")
        rest = text[:hist] + text[text.index("\n## 9. Thresholds"):]
        for stale in ("$170 to $280", "$510 to $840", "250 runs", "about $226"):
            self.assertNotIn(stale, rest)


class PlanTextStatesTheComputedTotals(unittest.TestCase):
    def render(self):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            m0_plan.main([])
        return out.getvalue()

    def test_owner_question_has_central_and_band_to_the_cent(self):
        t = m0_cost.totals()
        text = self.render()
        want = "%d runs, central %.2f USD, band %.2f to %.2f USD" % (t["runs"], t["central"], t["low"], t["high"])
        self.assertIn(want, text.split("## The plan")[0])

    def test_owner_question_s6_single_variant_figure_is_computed(self):
        s6 = [r for r in m0_cost.rows() if r["scenario"] == "S6"][0]["central"]
        want = "%.2f" % (m0_cost.totals()["central"] - s6 / 2)
        self.assertIn(want + " USD", self.render().split("## The plan")[0])

    def test_owner_question_says_where_the_figures_come_from(self):
        head = self.render().split("## The plan")[0]
        self.assertIn("m0_cost.py", head)
        self.assertIn("SPEC section 15", head)


if __name__ == "__main__":
    unittest.main()
