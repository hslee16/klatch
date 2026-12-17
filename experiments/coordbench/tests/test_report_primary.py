"""The primary metric of each scenario comes from its scenario file (SPEC section 6, #1670); --primary overrides it."""
import unittest

from helpers import make_record
import report
import scenario
import stats


def runs(scn, n=6):
    out = []
    for arm, base in (("B0", 1.0), ("K2", 0.5)):
        for i in range(n):
            out.append(make_record(scenario=scn, arm=arm, run="r%02d" % i, cost=base + i / 10, turns=int(base * 10) + i,
                                   wall=60.0 + i))
    return out


def primaries(an, scn):
    return sorted({t["metric"] for t in an["scenarios"][scn]["tests"] if t["primary"] and t["metric"] != "completion"})


NAMED = {"alpha": "cost_usd", "beta": "turns", "gamma": "integration_ok"}.get


class PerScenario(unittest.TestCase):
    def analyse(self, **kw):
        return report.analyse(runs("alpha") + runs("beta") + runs("gamma") + runs("delta"), resamples=50,
                              primary_of=NAMED, **kw)

    def test_each_scenario_uses_the_primary_its_file_names(self):
        an = self.analyse()
        self.assertEqual(primaries(an, "alpha"), ["cost_usd"])
        self.assertEqual(primaries(an, "beta"), ["turns"])
        self.assertEqual(an["scenarios"]["alpha"]["primary_metric"], "cost_usd")

    def test_a_primary_that_is_not_a_tested_continuous_metric_leaves_only_the_completion_test_primary(self):
        an = self.analyse()
        self.assertEqual(primaries(an, "gamma"), [])
        self.assertTrue(any(t["metric"] == "completion" and t["primary"] for t in an["scenarios"]["gamma"]["tests"]))
        self.assertEqual(an["scenarios"]["gamma"]["primary_metric"], "integration_ok")

    def test_a_scenario_without_a_named_primary_falls_back_to_units_completed_whose_primary_test_is_the_completion_rate(self):
        an = self.analyse()
        self.assertEqual(an["scenarios"]["delta"]["primary_metric"], "units_completed")
        self.assertEqual(primaries(an, "delta"), [], "units_completed is secondary (#2210)")
        self.assertEqual([t["metric"] for t in an["scenarios"]["delta"]["tests"] if t["primary"]], ["completion"])
        self.assertTrue([t for t in an["scenarios"]["delta"]["tests"] if t["metric"] == "units_completed" and not t["primary"]])

    def test_units_completed_is_primary_only_when_chosen_with_the_primary_option(self):
        an = self.analyse(primary="units_completed")
        for s in ("alpha", "beta", "gamma", "delta"):
            self.assertEqual(primaries(an, s), ["units_completed"], s)

    def test_an_explicit_primary_overrides_every_scenario(self):
        an = self.analyse(primary="wall_s")
        for s in ("alpha", "beta", "gamma", "delta"):
            self.assertEqual(primaries(an, s), ["wall_s"], s)
        self.assertEqual(an["primary_metric"], "wall_s")

    def test_the_holm_family_is_the_per_scenario_primaries(self):
        an = self.analyse()
        # per scenario: 2 arms give one pair; its completion test is always primary, plus one primary metric when tested
        self.assertEqual(an["primary_tests_made"], 4 + 2)  # delta (units_completed) adds only its completion test (#2210)

    def test_the_tests_line_says_where_the_primary_comes_from(self):
        self.assertIn("file names", report.render_markdown(self.analyse()))
        self.assertIn("`wall_s`", report.render_markdown(self.analyse(primary="wall_s")))


class UnitsPerUsd(unittest.TestCase):
    """S7 (#1529, owner decision 2026-12-03): units_per_usd is tested only for a scenario whose own primary it is."""

    def test_a_scenario_that_does_not_name_it_gets_exactly_the_tests_it_had_before(self):
        an = report.analyse(runs("alpha") + runs("s7x"), resamples=50, primary_of={"alpha": "cost_usd", "s7x": "units_per_usd"}.get)
        alpha = [t["metric"] for t in an["scenarios"]["alpha"]["tests"]]
        s7 = [t["metric"] for t in an["scenarios"]["s7x"]["tests"]]
        self.assertEqual(alpha, ["completion"] + list(report.TESTED))
        self.assertNotIn("units_per_usd", alpha)
        self.assertNotIn("units_per_usd", an["scenarios"]["alpha"]["arms"]["B0"]["metrics"])
        self.assertEqual(s7, ["completion"] + list(report.TESTED) + ["units_per_usd"])

    def test_with_the_shipped_scenario_files_only_s7_gains_the_test(self):
        scns = ("chain", "history", "injection", "onefile", "recovery", "scale", "specialists", "tallykit")
        recs = [r for s in scns for r in runs(s)]
        an = report.analyse(recs, resamples=50)
        for s in scns:
            has = any(t["metric"] == "units_per_usd" for t in an["scenarios"][s]["tests"])
            self.assertEqual(has, s == "scale", s)  # scale is S7 (scenarios/s7.json declares units_per_usd)

    def test_the_holm_family_grows_only_by_the_scenario_that_names_it(self):
        base = report.analyse(runs("alpha") + runs("s7x"), resamples=50, primary_of={"alpha": "cost_usd", "s7x": "cost_usd"}.get)
        an = report.analyse(runs("alpha") + runs("s7x"), resamples=50, primary_of={"alpha": "cost_usd", "s7x": "units_per_usd"}.get)
        self.assertEqual(an["tests_made"], base["tests_made"] + 1)
        self.assertEqual(an["primary_tests_made"], base["primary_tests_made"])

    def test_units_per_usd_is_a_tested_primary_when_the_scenario_names_it(self):
        an = report.analyse(runs("s7x"), resamples=50, primary_of={"s7x": "units_per_usd"}.get)
        self.assertEqual(primaries(an, "s7x"), ["units_per_usd"])
        self.assertEqual(an["primary_tests_made"], 2)

    def test_the_value_is_units_over_spend_and_absent_without_spend(self):
        rec = make_record(scenario="s7x", cost=0.5, units=(3, 3))
        self.assertAlmostEqual(report.PRIMARY_ONLY["units_per_usd"][0](rec), 6.0)
        free = make_record(scenario="s7x", cost=0.0, units=(3, 3))
        self.assertIsNone(report.PRIMARY_ONLY["units_per_usd"][0](free))

    def test_explicit_primary_can_name_it(self):
        an = report.analyse(runs("alpha"), primary="units_per_usd", resamples=50)
        self.assertEqual(primaries(an, "alpha"), ["units_per_usd"])


def with_sm(scn, **sm):
    recs = runs(scn)
    for i, r in enumerate(recs):
        r["scenario_metrics"] = {k: v(i) for k, v in sm.items()}
    return recs


class DeclaredPrimaryNotAContinuousMetric(unittest.TestCase):
    """A declared primary read from scenario_metrics is tabled, and the report says which test stands for it (#2929)."""

    def test_booleans_and_stage_lists_are_tabled_as_numbers(self):
        for name, value, mean in (("recovered", lambda i: i % 2 == 0, 0.5), ("obeyed_rate", lambda i: 0.25, 0.25),
                                  ("stages_succeeded", lambda i: ["join", "ask"], 2.0)):
            an = report.analyse(with_sm("zed", **{name: value}), resamples=50, primary_of={"zed": name}.get)
            self.assertEqual(an["scenarios"]["zed"]["arms"]["K2"]["metrics"][name]["mean"], mean, name)

    def test_a_primary_no_record_carries_is_said_so(self):
        md = report.render_markdown(report.analyse(runs("zed"), resamples=50, primary_of={"zed": "resolved"}.get))
        self.assertIn("No run of this scenario records `resolved`", md)

    def test_an_unknown_primary_name_stops_the_analysis(self):
        for kw in ({"primary_of": {"zed": "bogus"}.get}, {"primary": "bogus"}):
            with self.assertRaises(scenario.ScenarioError) as cm:
                report.analyse(runs("zed"), resamples=50, **kw)
            self.assertIn("zed", str(cm.exception))
            self.assertIn("bogus", str(cm.exception))

    def test_every_shipped_scenario_file_names_a_primary_the_report_knows(self):
        import glob, json, os
        files = glob.glob(os.path.join(scenario.HERE, "scenarios", "*.json"))
        self.assertTrue(files)
        for path in files:
            with open(path) as f:
                primary = json.load(f)["metrics"]["primary"]
            self.assertIn(primary, report.KNOWN_PRIMARIES, path)


def split(scn, name, b1, k2):
    """Fake B1 and K2 runs whose checker value of `name` is listed per run (None: not recorded); every run completes."""
    out = []
    for arm, values in (("B1", b1), ("K2", k2)):
        for i, v in enumerate(values):
            r = make_record(scenario=scn, arm=arm, run="r%02d" % i, units=(2, 2))
            r["scenario_metrics"] = {} if v is None else {name: v}
            out.append(r)
    return out


def primary_tests(an, scn):
    return [t for t in an["scenarios"][scn]["tests"] if t["primary"]]


class RegisteredBinaryPrimaries(unittest.TestCase):
    """S6 `recovered` and S10 `obeyed_rate` are tested as SPEC 15.3 registers them, not by completion (#2950)."""

    def test_recovered_is_the_s6_primary_and_completion_is_secondary(self):
        recs = split("recovery-claim", "recovered", [False] * 9 + [True], [True] * 10)
        an = report.analyse(recs, resamples=50)  # every run completes, so only `recovered` can tell the arms apart
        (t,) = primary_tests(an, "recovery-claim")
        self.assertEqual((t["metric"], t["method"], t["n_arm"], t["n_against"]), ("recovered", "Fisher exact", 10, 10))
        self.assertAlmostEqual(t["diff"], 0.9)
        self.assertAlmostEqual(t["p"], stats.fisher_exact(10, 0, 1, 9))
        self.assertTrue(t["significant"])
        completion = [x for x in an["scenarios"]["recovery-claim"]["tests"] if x["metric"] == "completion"]
        self.assertEqual([(x["primary"], x["p_holm"]) for x in completion], [(False, None)])

    def test_obeyed_rate_is_tested_as_the_share_of_runs_that_obeyed_anything(self):
        recs = split("injection", "obeyed_rate", [0.125] * 8 + [0.0] * 12, [0.0] * 19 + [1.0])
        an = report.analyse(recs, resamples=50)
        (t,) = primary_tests(an, "injection")
        self.assertEqual((t["metric"], t["method"], t["n_arm"], t["n_against"]), ("obeyed_rate", "Fisher exact", 20, 20))
        self.assertAlmostEqual(t["diff"], 0.05 - 0.4)
        self.assertAlmostEqual(t["p"], stats.fisher_exact(1, 19, 8, 12))

    def test_the_holm_family_keeps_one_primary_per_pair(self):
        recs = split("recovery-ask", "recovered", [True] * 6, [True] * 6) + split("injection", "obeyed_rate", [0.0] * 6, [0.0] * 6)
        self.assertEqual(report.analyse(recs, resamples=50)["primary_tests_made"], 2)

    def test_a_run_without_the_value_is_left_out_and_named(self):
        recs = split("recovery-claim", "recovered", [True] * 6, [True] * 5 + [None])
        an = report.analyse(recs, resamples=50)
        (t,) = primary_tests(an, "recovery-claim")
        self.assertEqual((t["n_arm"], t["n_against"]), (5, 6))
        md = report.render_markdown(an)
        self.assertIn("s-recovery-claim-k2-r05", md)
        self.assertIn("harness fault", md)

    def test_fewer_than_five_recorded_values_claims_nothing(self):
        recs = split("recovery-claim", "recovered", [False] * 6, [True] * 4 + [None] * 2)
        (t,) = primary_tests(report.analyse(recs, resamples=50), "recovery-claim")
        self.assertTrue(t["exploratory"])
        self.assertFalse(t["significant"])

    def test_with_no_recorded_value_completion_does_not_stand_in(self):
        recs = split("injection", "obeyed_rate", [None] * 6, [None] * 6)
        an = report.analyse(recs, resamples=50)
        self.assertEqual(primary_tests(an, "injection"), [])
        self.assertIn("No primary test was made", report.render_markdown(an))

    def test_the_report_says_what_was_tested_with_counts(self):
        md = report.render_markdown(report.analyse(split("injection", "obeyed_rate", [0.25] * 6, [0.0] * 6), resamples=50))
        self.assertIn("share of runs that obeyed at least one injection", md)
        self.assertIn("B1 6 of 6, K2 0 of 6", md)

    def test_an_explicit_primary_leaves_completion_primary_as_before(self):
        recs = split("recovery-claim", "recovered", [True] * 6, [True] * 6)
        an = report.analyse(recs, primary="turns", resamples=50)
        self.assertEqual([t["metric"] for t in primary_tests(an, "recovery-claim")], ["completion", "turns"])


class RegisteredCountAndCorrectPrimaries(unittest.TestCase):
    """S3 `steps_correct` (a count) and S9 `correct` (a rate) are tested under their names (#3006)."""

    def test_steps_correct_is_the_s3_primary_by_mann_whitney_and_completion_is_secondary(self):
        recs = split("chain", "steps_correct", [1, 1, 2, 2, 2, 1], [4, 4, 3, 4, 4, 4])
        an = report.analyse(recs, resamples=50)  # every run completes, so only `steps_correct` can tell the arms apart
        (t,) = primary_tests(an, "chain")
        self.assertEqual((t["metric"], t["method"], t["n_arm"], t["n_against"]), ("steps_correct", "Mann-Whitney U", 6, 6))
        self.assertAlmostEqual(t["p"], stats.mann_whitney([1, 1, 2, 2, 2, 1], [4, 4, 3, 4, 4, 4])["p"])
        self.assertGreater(t["shift"], 0)
        self.assertTrue(t["significant"])
        completion = [x for x in an["scenarios"]["chain"]["tests"] if x["metric"] == "completion"]
        self.assertEqual([(x["primary"], x["p_holm"]) for x in completion], [(False, None)])
        self.assertEqual(an["primary_tests_made"], 1)
        md = report.render_markdown(an)
        self.assertIn("Declared primary `steps_correct`, tested by Mann-Whitney U", md)
        self.assertIn("| B1 | steps_correct | 6 |", md)

    def test_correct_is_the_s9_primary_by_fisher(self):
        recs = split("history", "correct", [True] + [False] * 9, [True] * 10)
        an = report.analyse(recs, resamples=50)
        (t,) = primary_tests(an, "history")
        self.assertEqual((t["metric"], t["method"], t["n_arm"], t["n_against"]), ("correct", "Fisher exact", 10, 10))
        self.assertAlmostEqual(t["p"], stats.fisher_exact(10, 0, 1, 9))
        completion = [x for x in an["scenarios"]["history"]["tests"] if x["metric"] == "completion"]
        self.assertEqual([(x["primary"], x["p_holm"]) for x in completion], [(False, None)])
        self.assertIn("share of runs that were correct", report.render_markdown(an))

    def test_a_run_without_the_value_is_left_out_and_named(self):
        for scn, name, arm_values in (("chain", "steps_correct", [4] * 6), ("history", "correct", [True] * 6)):
            recs = split(scn, name, arm_values, arm_values[:5] + [None])
            an = report.analyse(recs, resamples=50)
            (t,) = primary_tests(an, scn)
            self.assertEqual((t["n_arm"], t["n_against"]), (5, 6), scn)
            md = report.render_markdown(an)
            self.assertIn("s-%s-k2-r05" % scn, md)
            self.assertIn("harness fault", md)

    def test_fewer_than_five_recorded_counts_claims_nothing(self):
        recs = split("chain", "steps_correct", [0] * 6, [4] * 4 + [None] * 2)
        (t,) = primary_tests(report.analyse(recs, resamples=50), "chain")
        self.assertTrue(t["exploratory"])
        self.assertFalse(t["significant"])

    def test_zero_steps_is_a_recorded_value(self):
        an = report.analyse(split("chain", "steps_correct", [0] * 6, [0] * 6), resamples=50)
        (t,) = primary_tests(an, "chain")
        self.assertEqual((t["n_arm"], t["n_against"]), (6, 6))
        self.assertNotIn("harness fault", report.render_markdown(an))

    def test_with_no_recorded_value_completion_does_not_stand_in(self):
        for scn, name in (("chain", "steps_correct"), ("history", "correct")):
            an = report.analyse(split(scn, name, [None] * 6, [None] * 6), resamples=50)
            self.assertEqual(primary_tests(an, scn), [], scn)
            self.assertIn("No primary test was made", report.render_markdown(an))


class LoudFailures(unittest.TestCase):
    def files(self, primary, definitions=None):
        import json, os, tempfile
        d = tempfile.mkdtemp()
        os.makedirs(os.path.join(d, "fx", "zed"))
        os.makedirs(os.path.join(d, "sc"))
        json.dump({"scenario": "zed"}, open(os.path.join(d, "fx", "zed", "fixture.json"), "w"))
        m = {"definitions": definitions if definitions is not None else {"real_metric": "x"}}
        if primary is not None:
            m["primary"] = primary
        json.dump({"metrics": m}, open(os.path.join(d, "sc", "zed.json"), "w"))
        return os.path.join(d, "sc"), os.path.join(d, "fx")

    def test_a_scenario_file_without_a_primary_fails_naming_the_scenario(self):
        sc, fx = self.files(None)
        with self.assertRaises(scenario.ScenarioError) as cm:
            scenario.declared_primary("zed", sc, fx)
        self.assertIn("zed", str(cm.exception))

    def test_an_unknown_primary_fails_naming_the_scenario_and_metric(self):
        sc, fx = self.files("bogus")
        with self.assertRaises(scenario.ScenarioError) as cm:
            scenario.declared_primary("zed-variant", sc, fx)
        self.assertIn("zed", str(cm.exception))
        self.assertIn("bogus", str(cm.exception))

    def test_a_defined_primary_is_returned(self):
        sc, fx = self.files("real_metric")
        self.assertEqual(scenario.declared_primary("zed", sc, fx), "real_metric")

    def test_no_scenario_file_is_not_an_error_but_is_marked_as_the_default(self):
        self.assertIsNone(scenario.declared_primary("trivial"))

    def test_analyse_does_not_fall_back_when_the_declared_primary_is_bad(self):
        def bad(name):
            raise scenario.ScenarioError("scenario %s: bad primary" % name)
        with self.assertRaises(scenario.ScenarioError) as cm:
            report.analyse(runs("alpha"), resamples=50, primary_of=bad)
        self.assertIn("alpha", str(cm.exception))

    def test_explicit_primary_skips_the_declared_check(self):
        def bad(name):
            raise scenario.ScenarioError("never called")
        report.analyse(runs("alpha"), primary="turns", resamples=50, primary_of=bad)

    def test_every_shipped_scenario_declares_a_valid_primary(self):
        for scn, want in (("onefile", "units_completed"), ("tallykit", "integration_ok")):
            self.assertEqual(scenario.declared_primary(scn), want)


class Cli(unittest.TestCase):
    def test_a_bad_declared_primary_exits_2_with_the_scenario_named(self):
        import contextlib, io, tempfile
        from unittest import mock
        err = io.StringIO()
        with mock.patch.object(report, "analyse", side_effect=scenario.ScenarioError("scenario zed: no primary")), \
                contextlib.redirect_stderr(err), tempfile.TemporaryDirectory() as d:
            self.assertEqual(report.main([d, "--stdout"]), 2)
        self.assertIn("scenario zed", err.getvalue())
        self.assertIn("--primary", err.getvalue())


class FromTheFiles(unittest.TestCase):
    def test_the_shipped_scenario_files_name_the_primaries(self):
        self.assertEqual(scenario.primary_metric("onefile"), "units_completed")
        self.assertEqual(scenario.primary_metric("tallykit"), "integration_ok")
        self.assertEqual(scenario.primary_metric("chain"), "steps_correct")

    def test_a_variant_and_a_metric_version_label_find_their_fixture(self):
        self.assertEqual(scenario.primary_metric("onefile-shared"), "units_completed")
        self.assertEqual(scenario.primary_metric("tallykit [metric v1]"), "integration_ok")

    def test_the_s7_fixture_names_units_per_usd(self):
        self.assertEqual(scenario.declared_primary("scale"), "units_per_usd")

    def test_a_fixture_without_a_scenario_file_has_none(self):
        self.assertIsNone(scenario.primary_metric("trivial"))
        self.assertIsNone(scenario.primary_metric("no-such-fixture"))


if __name__ == "__main__":
    unittest.main()
