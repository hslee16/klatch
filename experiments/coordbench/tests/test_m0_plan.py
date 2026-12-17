"""The M0 runbook generator (#1380): it prints the ordered commands, the cost and the approval template, and runs nothing."""
import ast
import contextlib
import io
import json
import os
import re
import subprocess
import tempfile
import unittest
from unittest import mock

from helpers import BENCH  # noqa: F401
import approval
import fixture as fixture_mod
import m0_cost
import m0_plan
import runcli

SPEC = os.path.join(BENCH, "SPEC.md")


def spec_section_15():
    with open(SPEC, encoding="utf-8") as f:
        text = f.read()
    start = text.index("\n## 15. ")
    return text[start:]


def spec_m0_rows():
    """(scenario, fixture, arms) of the rows of the 15.3 table that run at M0, read from SPEC.md itself."""
    rows = {}
    for line in spec_section_15().splitlines():
        m = re.match(r"\| (S\d+)( [^|]*)? \| ([^|]+) \| ([^|]+) \| `[a-z_]+`", line)
        if not m or "not at M0" in (m.group(2) or ""):
            continue
        rows[m.group(1)] = (m.group(3).strip().split()[0], tuple(a.strip() for a in m.group(4).split(",")))
    return rows


def spec_8_1_runs(scenario_prefix):
    """The Runs column of the SPEC 8.1 cost table for the row that starts with the scenario, read from SPEC.md itself."""
    with open(SPEC, encoding="utf-8") as f:
        text = f.read()
    sect = text[text.index("### 8.1 Cost model"):text.index("## 9. Thresholds")]
    for line in sect.splitlines():
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) > 3 and (cells[0] == scenario_prefix or cells[0].startswith(scenario_prefix + " ")):
            return int(cells[3])
    raise AssertionError("no row for %s in SPEC 8.1" % scenario_prefix)


def run_main(argv=()):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = m0_plan.main(list(argv))
    return code, out.getvalue()


class WhatIsPlanned(unittest.TestCase):
    def test_scenarios_and_arms_are_exactly_the_specs(self):
        want = spec_m0_rows()
        self.assertEqual(sorted(want), ["S1", "S10", "S2", "S3", "S4", "S6"])
        got = {}
        for c in m0_plan.commands():
            got.setdefault(c["scenario"], set()).update(c["arms"])
        self.assertEqual({k: tuple(sorted(v)) for k, v in got.items()}, {k: tuple(sorted(a)) for k, (_, a) in want.items()})

    def test_fixtures_come_from_the_scenario_files_and_the_spec(self):
        want = spec_m0_rows()
        for c in m0_plan.commands():
            self.assertEqual(c["fixture"], want[c["scenario"]][0])

    def test_nothing_but_the_m0_set_and_arms_match_the_cost_table(self):
        self.assertEqual(sorted({c["scenario"] for c in m0_plan.commands()}), sorted(m0_cost.ARMS))
        for c in m0_plan.commands():
            self.assertEqual(tuple(c["arms"]), tuple(m0_cost.ARMS[c["scenario"]]))

    def test_s2_is_the_shared_topology_and_s6_has_both_variants(self):
        by = {(c["scenario"], c["variant"]) for c in m0_plan.commands()}
        self.assertIn(("S2", "shared"), by)
        self.assertNotIn(("S2", None), by)
        self.assertIn(("S6", "claim"), by)
        self.assertIn(("S6", "ask"), by)
        self.assertNotIn(("S6", "default"), by)
        self.assertNotIn(("S6", None), by)

    def test_run_counts_are_section_15(self):
        runs = {}
        for c in m0_plan.commands():
            runs[c["scenario"]] = runs.get(c["scenario"], 0) + c["runs"]
        self.assertEqual(runs, {"S1": 40, "S2": 80, "S3": 40, "S4": 30, "S6": 60, "S10": 40})
        self.assertEqual(m0_plan.total_runs(), 290)

    def test_s6_run_count_equals_the_spec_8_1_figure_and_the_15_4_text(self):
        s6 = sum(c["runs"] for c in m0_plan.commands() if c["scenario"] == "S6")
        self.assertEqual(s6, 60)  # 3 arms x 10 runs x 2 variants (owner decision 2026-12-05)
        self.assertEqual(s6, spec_8_1_runs("S6"))
        self.assertIn("%d S6 runs" % s6, spec_section_15())
        self.assertEqual(s6, [r for r in m0_cost.rows() if r["scenario"] == "S6"][0]["runs"])

    def test_spec_8_1_total_is_the_sum_of_its_rows(self):
        total = sum(spec_8_1_runs(x) for x in ("S1", "S2 (T-shared)", "S3", "S4", "S5", "S6 (two variants, N = 10 each)"))
        with open(SPEC, encoding="utf-8") as f:
            self.assertIn("| Total | | | %d |" % total, f.read())

    def test_record_scenario_names_are_the_fixture_names(self):
        for c in m0_plan.commands():
            fx = fixture_mod.Fixture(c["fixture"], variant=c["variant"])
            self.assertEqual(c["record_scenario"], fx.name)

    def test_order_follows_the_spec_table(self):
        order = [c["scenario"] for c in m0_plan.commands()]
        self.assertEqual(order, ["S1", "S2", "S3", "S4", "S6", "S6", "S10"])


class Holm(unittest.TestCase):
    def test_family_is_nineteen_and_by_scenario_as_in_15_5(self):
        fam = m0_plan.holm_family()
        self.assertEqual(sum(fam.values()), 19)
        self.assertEqual(fam, {"S1": 4, "S2": 4, "S3": 4, "S4": 2, "S6": 4, "S10": 1})
        self.assertIn("That is 19 tests", spec_section_15().replace("that is 19 tests", "That is 19 tests"))


class Cost(unittest.TestCase):
    def test_totals_match_the_cost_model(self):
        t, want = m0_plan.totals(), m0_cost.totals()
        for k in ("runs", "central", "low", "high"):
            self.assertAlmostEqual(t[k], want[k], places=6, msg=k)

    def test_per_scenario_cost_matches_the_cost_table(self):
        got = {}
        for c in m0_plan.commands():
            got[c["scenario"]] = got.get(c["scenario"], 0) + c["central"]
        for r in m0_cost.rows():
            self.assertAlmostEqual(got[r["scenario"]], r["central"], places=6)

    def test_per_run_figures_are_the_cells_of_the_cost_model(self):
        for c in m0_plan.commands():
            for cell in c["cells"]:
                want = m0_cost.cell(c["scenario"], cell["arm"])["per_run"] * m0_cost.cost_ratio("haiku")
                self.assertAlmostEqual(cell["per_run"], want)

    def test_command_suite_caps_follow_spec_8_1_and_the_scenario_files(self):
        cm = runcli.load_cost_model()
        by = {c["record_scenario"]: c for c in m0_plan.commands()}
        for c in by.values():
            planned = cm["per_run_haiku_usd"].get(c["scenario"].lower(), 0.5) * c["runs"] * m0_cost.cost_ratio("haiku")
            self.assertAlmostEqual(c["suite_cap_usd"], planned * cm["suite_cap_factor"], places=6)
        self.assertAlmostEqual(by["tallykit"]["suite_cap_usd"], 13.0)
        self.assertAlmostEqual(by["onefile-shared"]["suite_cap_usd"], 7.8)
        self.assertAlmostEqual(by["recovery-claim"]["suite_cap_usd"], 3.9)

    def test_the_caps_do_not_span_the_commands_and_the_plan_says_so(self):
        code, out = run_main()
        self.assertEqual(code, 0)
        self.assertIn("each run.py call enforces its own suite cap", out)
        self.assertAlmostEqual(m0_plan.sum_of_suite_caps(), sum(c["suite_cap_usd"] for c in m0_plan.commands()))


class PlanCap(unittest.TestCase):
    def test_every_command_carries_the_plan_cap_flags_as_shell_variables(self):
        for c in m0_plan.commands():
            a = runcli.parse_args([x.replace("$MAX_PLAN_USD", "9") for x in c["argv"]])
            self.assertEqual(a.plan_spend_file, "$PLAN_SPEND_FILE")
            self.assertEqual(a.max_plan_usd, 9.0)
        for c in m0_plan.commands():
            self.assertIn("--plan-spend-file", c["argv"])
            self.assertIn("--max-plan-usd", c["argv"])

    def test_the_text_prints_the_flags_the_init_step_and_the_owner_decision_without_a_number(self):
        code, out = run_main()
        self.assertIn('--plan-spend-file "$PLAN_SPEND_FILE" --max-plan-usd "$MAX_PLAN_USD"', out)
        self.assertIn('planspend.py init "$PLAN_SPEND_FILE"', out)
        self.assertIn("plan_budget_usd", out)
        self.assertIn("a number is not proposed here", out)
        self.assertEqual(out.count('planspend.py init "$PLAN_SPEND_FILE"'), 1)

    def test_the_init_step_comes_before_the_first_paid_command(self):
        code, out = run_main()
        self.assertLess(out.index("planspend.py init"), out.index("## The paid runs"))


class Commands(unittest.TestCase):
    def test_every_command_parses_with_the_real_cli(self):
        for c in m0_plan.commands():
            a = runcli.parse_args([x.replace("$MAX_PLAN_USD", "9") for x in c["argv"]])
            self.assertEqual(a.driver, "claude")
            self.assertEqual(a.suite_id, "m0")
            self.assertEqual(a.seed, 1000)
            self.assertEqual(a.model, "claude-haiku-5-5")
            self.assertEqual(a.arm.split(","), list(c["arms"]))
            self.assertEqual(a.runs, c["runs"] // len(c["arms"]))
            self.assertEqual(a.fixture, c["fixture"])
            self.assertEqual(a.variant, c["variant"])
            self.assertEqual(a.max_run_usd, c["per_run_cap_usd"])
            self.assertEqual(a.max_suite_usd, c["suite_cap_usd"])
            self.assertFalse(a.dry_run)
            self.assertTrue(a.budget_approved_in)
            self.assertFalse(a.committed_facts)

    def test_dry_run_commands_differ_only_by_the_flag(self):
        for c in m0_plan.commands():
            self.assertEqual(c["dry_argv"], c["argv"] + ["--dry-run"])

    def test_arm_prompts_and_scenario_files_exist(self):
        for c in m0_plan.commands():
            for arm in c["arms"]:
                self.assertTrue(os.path.exists(os.path.join(BENCH, "arms", arm + ".md")), arm)
            self.assertTrue(os.path.exists(os.path.join(BENCH, "scenarios", c["scenario"].lower() + ".json")))

    def test_the_text_names_every_command_in_order_with_shell_variables_not_secrets(self):
        code, out = run_main()
        pos = -1
        for c in m0_plan.commands():
            line = "python3 experiments/coordbench/run.py " + " ".join(m0_plan.quote(x) for x in c["argv"])
            self.assertIn(line, out)
            self.assertGreater(out.index(line), pos)
            pos = out.index(line)
        self.assertIn("$APPROVAL_FILE", out)
        self.assertNotIn("sk-", out)

    def test_report_and_checks_steps_are_printed(self):
        code, out = run_main()
        self.assertIn("preregister.py check", out)
        self.assertIn("report.py", out)
        self.assertIn("--check-ledger", out)

    def test_no_em_dash_anywhere_in_the_output(self):
        code, out = run_main()
        self.assertNotIn("—", out)
        self.assertNotIn("—", m0_plan.approval_template_text())


class DryRuns(unittest.TestCase):
    def test_every_dry_run_command_is_accepted_by_run_py_and_starts_nothing(self):
        import run
        with tempfile.TemporaryDirectory() as d:
            sub = {"$CLAUDE_BIN": "claude", "$KLATCH_BIN": os.path.join(d, "klatch"), "$KLATCH_COMMIT": "abc",
                   "$LOGS_DIR": os.path.join(d, "logs"), "$APPROVAL_FILE": os.path.join(d, "none.json"),
                   "$PLAN_SPEND_FILE": os.path.join(d, "plan-spend.json"), "$MAX_PLAN_USD": "100"}
            for c in m0_plan.commands():
                argv = [sub.get(x, x) for x in c["dry_argv"]] + ["--results-dir", os.path.join(d, "results"), "--tmp-root", d]
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    code = run.main(argv)
                self.assertEqual(code, 0, c["record_scenario"])
                self.assertIn("%d runs" % c["runs"], out.getvalue())
            self.assertEqual(sorted(os.listdir(d)), [])


class NeverRunsAnything(unittest.TestCase):
    def test_source_imports_no_process_module(self):
        with open(os.path.join(BENCH, "m0_plan.py"), encoding="utf-8") as f:
            tree = ast.parse(f.read())
        names = set()
        for n in ast.walk(tree):
            if isinstance(n, ast.Import):
                names |= {a.name.split(".")[0] for a in n.names}
            elif isinstance(n, ast.ImportFrom):
                names.add((n.module or "").split(".")[0])
        self.assertFalse(names & {"subprocess", "multiprocessing", "socket", "urllib", "http", "requests", "pty"}, names)
        for bad in ("os.system", "os.exec", "os.spawn", "os.popen", "Popen"):
            with open(os.path.join(BENCH, "m0_plan.py"), encoding="utf-8") as f:
                self.assertNotIn(bad, f.read())

    def test_runs_without_a_key_and_starts_no_process(self):
        boom = mock.Mock(side_effect=AssertionError("a process was started"))
        env = {k: v for k, v in os.environ.items() if "KEY" not in k and "TOKEN" not in k}
        with mock.patch.dict(os.environ, env, clear=True), mock.patch.object(subprocess, "Popen", boom), \
                mock.patch.object(subprocess, "run", boom), mock.patch.object(os, "system", boom):
            code, out = run_main()
        self.assertEqual(code, 0)
        boom.assert_not_called()

    def test_a_key_in_the_environment_is_never_printed(self):
        with mock.patch.dict(os.environ, {"ANTHROPIC_API_KEY": "sk-sentinel-xyz"}):
            code, out = run_main()
        self.assertNotIn("sk-sentinel-xyz", out)

    def test_writes_nothing_without_out(self):
        with tempfile.TemporaryDirectory() as d:
            cwd = os.getcwd()
            os.chdir(d)
            try:
                run_main()
                self.assertEqual(os.listdir(d), [])
            finally:
                os.chdir(cwd)


class ApprovalTemplate(unittest.TestCase):
    def template(self):
        return json.loads(m0_plan.approval_template_text())

    def test_has_every_field_of_section_8(self):
        t = self.template()
        for k in approval.FIELDS:
            self.assertIn(k, t)
        self.assertEqual(t["models"], ["claude-haiku-5-5"])

    def test_invents_no_budget_and_refuses_as_it_stands(self):
        t = self.template()
        self.assertNotIsInstance(t["suite_budget_usd"], (int, float))
        self.assertNotIsInstance(t["per_run_cap_usd"], (int, float))
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "approval.json")
            with open(p, "w") as f:
                f.write(m0_plan.approval_template_text())
            with self.assertRaises(approval.ApprovalError):
                approval.load(p, "claude-haiku-5-5", None, None, None)

    def test_a_filled_copy_loads(self):
        t = self.template()
        t.update(approved_by="x", approved_on="2026-12-05", expires_on="2999-01-01", suite_budget_usd=100.0, per_run_cap_usd=6.0,
                 plan_budget_usd=250.0)
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "approval.json")
            with open(p, "w") as f:
                json.dump(t, f)
            got = approval.load(p, "claude-haiku-5-5", None, None, None)
        self.assertEqual(got["suite_usd"], 100.0)
        self.assertEqual(got["plan_usd"], 250.0)

    def test_template_carries_the_plan_budget_field_unfilled(self):
        t = self.template()
        self.assertIn("plan_budget_usd", t)
        self.assertNotIsInstance(t["plan_budget_usd"], (int, float))
        self.assertIn("plan_budget_usd", approval.OPTIONAL)
        filled = dict(t, approved_by="x", approved_on="2026-12-05", expires_on="2999-01-01", suite_budget_usd=100.0, per_run_cap_usd=6.0)
        with tempfile.TemporaryDirectory() as d:  # every other field filled, the plan budget left as the template has it: refused
            p = os.path.join(d, "approval.json")
            with open(p, "w") as f:
                json.dump(filled, f)
            with self.assertRaises(approval.ApprovalError):
                approval.load(p, "claude-haiku-5-5", None, None, None)

    def test_out_flag_writes_only_the_template_and_refuses_to_overwrite(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "approval.json")
            code, out = run_main(["--approval-template", p])
            self.assertEqual(code, 0)
            with open(p) as f:
                self.assertEqual(json.load(f), self.template())
            code, out = run_main(["--approval-template", p])
            self.assertEqual(code, 2)


class Questions(unittest.TestCase):
    def test_open_questions_are_listed_for_the_human(self):
        code, out = run_main()
        self.assertIn("TO DECIDE (owner)", out)
        self.assertIn("one whole unit", out)
        self.assertIn("B1", out)


if __name__ == "__main__":
    unittest.main()
