"""Per-model reporting (#1464): the report splits results per model, refuses to pool records of different models unless told to,
m0_cost prices the plan for another model from prices.json and refuses an unpriced one, and the detectable-effect table
comes from stats.py. No model, no spend."""
import contextlib
import io
import json
import os
import shutil
import tempfile
import unittest

from helpers import BENCH, make_record  # noqa: F401
import m0_cost
import report
import stats


def write(root, rec):
    d = os.path.join(root, rec["milestone"], rec["scenario"], rec["arm"])
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, rec["run_id"] + ".json"), "w") as f:
        json.dump(rec, f)


def fill(root, model, resolved, n=6):
    for arm in ("B0", "B1"):
        for i in range(n):
            r = make_record(arm=arm, run="%s%02d" % (model, i), suite="s-" + model, units=(2, 2 if arm == "B1" else i % 3))
            r["models"] = {"agent": model, "roles": None, "resolved_ids": [resolved]}
            write(root, r)


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="coordbench-split-")
        self.addCleanup(lambda: shutil.rmtree(self.tmp, ignore_errors=True))

    def run_report(self, *extra):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = report.main([self.tmp, "--stdout", "--resamples", "200"] + list(extra))
        return code, out.getvalue(), err.getvalue()


class ReportSplit(Base):
    def setUp(self):
        super().setUp()
        fill(self.tmp, "haiku", "claude-haiku-4-5")
        fill(self.tmp, "sonnet", "claude-sonnet-4-5")

    def test_two_models_render_two_tables_and_no_pooled_row(self):
        code, out, _ = self.run_report()
        self.assertEqual(code, 0)
        self.assertIn("## Model: claude-haiku-4-5", out)
        self.assertIn("## Model: claude-sonnet-4-5", out)
        self.assertEqual(out.count("Scenario trivial"), 2)  # one scenario section per model, none pooled
        self.assertIn("never pooled", out)

    def test_analysis_json_has_one_analysis_per_model(self):
        path = os.path.join(self.tmp, "an.json")
        self.run_report("--json", path)
        with open(path) as f:
            an = json.load(f)
        self.assertEqual(sorted(an["models"]), ["claude-haiku-4-5", "claude-sonnet-4-5"])
        self.assertEqual(an["models"]["claude-haiku-4-5"]["records"], 12)

    def test_analyse_refuses_a_mixed_pool_by_default(self):
        recs, _ = report.load_results(self.tmp)
        with self.assertRaises(report.PoolError) as cm:
            report.analyse(recs)
        self.assertIn("SPEC 2.3 rule 6", str(cm.exception))
        self.assertEqual(report.analyse(recs, allow_pool_models=True)["records"], 24)

    def test_explicit_flag_pools_and_says_why_it_is_not_a_model_comparison(self):
        code, out, _ = self.run_report("--pool-models")
        self.assertEqual(code, 0)
        self.assertNotIn("## Model:", out)
        self.assertIn("pooled across models on request", out)
        self.assertIn("claude-haiku-4-5", out)

    def test_model_key_prefers_resolved_ids(self):
        self.assertEqual(report.model_key({"models": {"agent": "x", "resolved_ids": []}}), "x")
        self.assertEqual(report.model_key({"models": {"agent": "x", "resolved_ids": ["b", "a"]}}), "a+b")


class CostForModel(unittest.TestCase):
    def test_sonnet_is_priced_from_prices_json_against_haiku(self):
        self.assertAlmostEqual(m0_cost.price_ratio("sonnet-4"), 3.0)
        self.assertAlmostEqual(m0_cost.price_ratio("opus"), 5.0)
        self.assertAlmostEqual(m0_cost.price_ratio("haiku-4-5"), 1.0)

    def test_cost_model_ratios_agree_with_prices_json(self):
        # cost_model.json sizes the dry-run estimate, prices.json the M0 table and the live estimate: one ratio per model
        with open(os.path.join(m0_cost.HERE, "cost_model.json"), encoding="utf-8") as f:
            planned = json.load(f)["model_ratio"]
        for model, ratio in planned.items():
            self.assertAlmostEqual(ratio, m0_cost.cost_ratio(model), msg=model)

    def test_totals_scale_by_the_ratio(self):
        h = m0_cost.totals("haiku-4-5")
        s = m0_cost.totals("sonnet-4")
        self.assertAlmostEqual(s["central"], 3.0 * h["central"])
        self.assertEqual(s["runs"], h["runs"])

    def test_unpriced_or_fake_model_is_refused_not_guessed(self):
        for bad in ("gemini", "fake", ""):
            with self.assertRaises(m0_cost.UnpricedModel):
                m0_cost.price_ratio(bad)

    def test_nonuniform_price_rows_are_refused(self):
        prices = {"per_mtok": {"haiku-4-5": {"input": 1, "output": 5, "cache_read": .1, "cache_creation": 1.25},
                               "x": {"input": 2, "output": 5, "cache_read": .1, "cache_creation": 1.25}}}
        with self.assertRaises(m0_cost.UnpricedModel):
            m0_cost.price_ratio("x", prices)

    def test_runs_per_arm_that_fit_a_budget(self):
        per = sum(c["per_run"] for r in m0_cost.rows("haiku-4-5") for c in r["cells"]) * 3.0
        self.assertEqual(m0_cost.n_for_budget("sonnet-4", per * 7.5), 7)
        self.assertEqual(m0_cost.n_for_budget("sonnet-4", per * 0.5), 0)

    def test_render_for_a_model_names_it_and_the_ratio(self):
        text = m0_cost.render("opus", budget=500.0)
        self.assertIn("opus", text)
        self.assertIn("5.0", text)
        self.assertIn("same tokens", text)
        self.assertNotIn("\u2014", text)

    def test_cli_refuses_unpriced_model_with_exit_2(self):
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            self.assertEqual(m0_cost.main(["--model", "gemini"]), 2)
        self.assertIn("no price", err.getvalue())


class Detectable(unittest.TestCase):
    def test_n10_detects_0_9_against_0_2(self):
        self.assertGreaterEqual(stats.fisher_power(10, 0.2, 0.9), 0.8)
        self.assertLess(stats.fisher_power(10, 0.2, 0.8), 0.8)
        d = stats.detectable_effect(10, 0.2)
        self.assertTrue(0.85 <= d <= 0.9, d)

    def test_power_at_no_effect_is_at_most_alpha(self):
        self.assertLessEqual(stats.fisher_power(10, 0.5, 0.5), 0.05)

    def test_larger_n_detects_smaller_differences(self):
        self.assertLess(stats.detectable_effect(20, 0.2), stats.detectable_effect(10, 0.2))

    def test_none_when_even_a_certain_outcome_is_not_enough(self):
        self.assertIsNone(stats.detectable_effect(2, 0.5))

    def test_table_states_alpha_and_power_and_has_no_em_dash(self):
        text = stats.detectable_table([10, 20], [0.2, 0.5])
        self.assertIn("alpha 0.05", text)
        self.assertIn("power 0.8", text)
        self.assertNotIn("\u2014", text)

    def test_m0_cost_prints_the_table_for_the_planned_n(self):
        text = m0_cost.render("sonnet", budget=500.0)
        self.assertIn("Detectable effect", text)
        self.assertIn("| 20 |", text)  # S2 and S6 plan 20 per arm


if __name__ == "__main__":
    unittest.main()
