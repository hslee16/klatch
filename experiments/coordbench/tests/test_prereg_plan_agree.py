"""SPEC section 15 (the registered M0 scope) must equal what m0_cost.py and m0_plan.py plan (#1466 audit, 2026-12-05).

The section is parsed, not copied: the scenarios and their arms from the 15.3 table, the runs per arm from the 15.4 bullet,
the Holm family size from 15.5. The plan side is `m0_cost` (ARMS, RUNS_PER_ARM, rows) and `m0_plan` (commands from the scenario
files). Nothing is run, no model, nothing spent."""
import os
import re
import unittest

from helpers import BENCH  # noqa: F401
import m0_cost
import m0_plan
import preregister

SPEC_PATH = os.path.join(BENCH, "SPEC.md")


def section():
    return preregister.section_text(SPEC_PATH)


def registered_arms():
    """{scenario: set of arms} for the rows of the 15.3 table that run at M0 (a row marked 'not at M0' is left out)."""
    out = {}
    for line in section().splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) < 5 or not re.match(r"S\d+\b", cells[0]) or "not at M0" in cells[0]:
            continue
        out[cells[0].split()[0]] = set(a.strip() for a in cells[2].split(","))
    return out


def registered_n():
    """{scenario: runs per arm per cell} from the 15.4 'N per arm' bullet."""
    text = " ".join(section().split())
    n = {}
    m = re.search(r"(\d+) for ((?:S\d+(?:, | and )?)+)", text)
    assert m, "15.4 N bullet: first group not found"
    for s in re.findall(r"S\d+", m.group(2)):
        n[s] = int(m.group(1))
    m = re.search(r"; (\d+) for S2 \(T-shared\) and for S10", text)
    assert m, "15.4 N bullet: S2 and S10 group not found"
    n["S2"] = n["S10"] = int(m.group(1))
    m = re.search(r"(\d+) per arm for each S6 variant", text)
    assert m, "15.4 N bullet: S6 not found"
    n["S6"] = int(m.group(1))
    return n


def registered_variants():
    """S6 reports two variants, each its own cell (15.3 and 15.4); every other M0 scenario is one cell."""
    assert "`claim` and `ask`" in section()
    return {"S6": 2}


def registered_runs():
    arms, n, var = registered_arms(), registered_n(), registered_variants()
    return {s: n[s] * len(a) * var.get(s, 1) for s, a in arms.items()}


def planned_arms_from_commands():
    out = {}
    for c in m0_plan.commands():
        out.setdefault(c["scenario"], set()).update(c["arms"])
    return out


class RegisteredScope(unittest.TestCase):
    def test_the_parser_finds_the_m0_scenarios(self):
        self.assertEqual(sorted(registered_arms()), ["S1", "S10", "S2", "S3", "S4", "S6"])
        self.assertEqual(sorted(registered_n()), ["S1", "S10", "S2", "S3", "S4", "S6"])

    def test_scenarios_equal_m0_cost(self):
        self.assertEqual(set(registered_arms()), set(m0_cost.ARMS))

    def test_scenarios_equal_m0_plan(self):
        self.assertEqual(set(registered_arms()), set(planned_arms_from_commands()))

    def test_arms_equal_m0_cost(self):
        for scn, arms in registered_arms().items():
            self.assertEqual(arms, set(m0_cost.ARMS[scn]), scn)

    def test_arms_equal_m0_plan(self):
        planned = planned_arms_from_commands()
        for scn, arms in registered_arms().items():
            self.assertEqual(arms, planned[scn], scn)

    def test_runs_per_scenario_equal_m0_cost(self):
        cost = {r["scenario"]: r["runs"] for r in m0_cost.rows()}
        self.assertEqual(registered_runs(), cost)

    def test_runs_per_scenario_equal_m0_plan(self):
        plan = {}
        for c in m0_plan.commands():
            plan[c["scenario"]] = plan.get(c["scenario"], 0) + c["runs"]
        self.assertEqual(registered_runs(), plan)

    def test_runs_per_arm_equal_m0_plan_per_cell(self):
        n = registered_n()
        for c in m0_plan.commands():
            self.assertEqual(c["n_per_arm"], n[c["scenario"]], c["record_scenario"])

    def test_total_runs_agree_across_the_three(self):
        total = sum(registered_runs().values())
        self.assertEqual(total, m0_cost.totals()["runs"])
        self.assertEqual(total, m0_plan.total_runs())

    def test_holm_family_is_the_registered_nineteen(self):
        self.assertIn("19 tests", section())
        self.assertEqual(sum(m0_plan.holm_family().values()), 19)


class SectionTenPointsAtFifteen(unittest.TestCase):
    def test_section_10_says_the_m0_rules_are_in_section_15(self):
        with open(SPEC_PATH, encoding="utf-8") as f:
            text = f.read()
        m = re.search(r"^## 10\. .*?(?=^## 11\.)", text, re.S | re.M)
        self.assertIsNotNone(m)
        flat = " ".join(m.group(0).split())
        self.assertRegex(flat, r"registered rules[^.]*section 15|section 15[^.]*registered rules")


if __name__ == "__main__":
    unittest.main()
