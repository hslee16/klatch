"""The paired analysis and its refusal to run unblinded (#1465). Synthetic data only."""
import json
import os
import random
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import analyze
import pair
import stats

ARMS = ["with-klatch", "without-klatch"]
SHA = "cafe" * 16
METRICS = ("completed", "human_interventions", "merge_conflicts", "rework_commits", "wall_s", "cost_usd")
K = {"completed": 1, "human_interventions": 1, "merge_conflicts": 0, "rework_commits": 1, "wall_s": 100, "cost_usd": 1.0}
C = {"completed": 1, "human_interventions": 3, "merge_conflicts": 1, "rework_commits": 3, "wall_s": 200, "cost_usd": 2.0}


def plan4():
    tickets = [{"number": 9001, "files": 1, "lines": 10}, {"number": 9002, "files": 1, "lines": 11},
               {"number": 9003, "files": 2, "lines": 40}, {"number": 9004, "files": 2, "lines": 42}]
    return pair.make_plan(tickets, seed=3, arms=ARMS)


def arm_of(plan):
    return {t["number"]: t["arm"] for p in plan["pairs"] for t in p["tickets"]}


def results(plan, k=None, c=None):
    """One row per ticket; k and c are the metric values for the first and the second arm."""
    k, c = k or K, c or C
    rows = []
    for t, a in sorted(arm_of(plan).items()):
        rows.append(dict({"ticket": t, "arm": a}, **(k if a == ARMS[0] else c)))
    return {"schema": 1, "plan_sha256": SHA, "rows": rows}


def key_and_reviews(plan, blinded=True, findings=None, text="looks fine"):
    ids = {"R%02d" % (i + 1): t for i, t in enumerate(sorted(arm_of(plan)))}
    key = {"schema": 1, "seed": 1, "plan_sha256": SHA,
           "packets": {i: {"ticket": t, "arm": arm_of(plan)[t]} for i, t in ids.items()}}
    revs = {"schema": 1, "blinded": blinded,
            "reviews": [{"packet": i, "findings": (findings or {}).get(arm_of(plan)[t], 1), "notes": text}
                        for i, t in ids.items()]}
    return key, revs


def run(plan=None, res=None, key=None, revs=None, sha=SHA, **kw):
    plan = plan or plan4()
    res = res or results(plan)
    k, r = key_and_reviews(plan)
    return analyze.analyze(plan, sha, res, key or k, revs or r, **kw)


class Refusals(unittest.TestCase):
    def test_runs_when_blinded_and_consistent(self):
        self.assertEqual(run()["n_pairs"], 2)

    def test_refuses_reviews_that_say_they_are_not_blinded(self):
        k, r = key_and_reviews(plan4(), blinded=False)
        with self.assertRaises(analyze.Unblinded):
            run(key=k, revs=r)

    def test_refuses_when_blinded_flag_is_missing(self):
        k, r = key_and_reviews(plan4())
        del r["blinded"]
        with self.assertRaises(analyze.Unblinded):
            run(key=k, revs=r)

    def test_refuses_when_a_review_names_an_arm(self):
        k, r = key_and_reviews(plan4(), text="this one is clearly the without-klatch arm")
        with self.assertRaises(analyze.Unblinded):
            run(key=k, revs=r)

    def test_refuses_when_a_review_names_a_ticket_number(self):
        k, r = key_and_reviews(plan4(), text="see ticket 9003")
        with self.assertRaises(analyze.Unblinded):
            run(key=k, revs=r)

    def test_refuses_without_reviews(self):
        k, r = key_and_reviews(plan4())
        r["reviews"] = []
        with self.assertRaises(analyze.Unblinded):
            run(key=k, revs=r)

    def test_refuses_when_a_packet_has_no_review(self):
        k, r = key_and_reviews(plan4())
        r["reviews"] = r["reviews"][:-1]
        with self.assertRaises(analyze.Unblinded):
            run(key=k, revs=r)

    def test_refuses_a_review_of_an_unknown_packet(self):
        k, r = key_and_reviews(plan4())
        r["reviews"][0]["packet"] = "R99"
        with self.assertRaises(analyze.Unblinded):
            run(key=k, revs=r)

    def test_refuses_results_for_another_plan(self):
        with self.assertRaises(analyze.AnalyzeError):
            run(sha="0" * 64)

    def test_refuses_a_key_for_another_plan(self):
        k, r = key_and_reviews(plan4())
        k["plan_sha256"] = "0" * 64
        with self.assertRaises(analyze.AnalyzeError):
            run(key=k, revs=r)

    def test_refuses_a_row_in_the_wrong_arm(self):
        plan = plan4()
        res = results(plan)
        res["rows"][0]["arm"] = [a for a in ARMS if a != res["rows"][0]["arm"]][0]
        with self.assertRaises(analyze.AnalyzeError):
            run(plan=plan, res=res)

    def test_refuses_a_ticket_with_no_row(self):
        plan = plan4()
        res = results(plan)
        res["rows"] = res["rows"][:-1]
        with self.assertRaises(analyze.AnalyzeError):
            run(plan=plan, res=res)

    def test_non_numeric_metric_is_refused(self):
        plan = plan4()
        res = results(plan)
        res["rows"][0]["wall_s"] = "fast"
        with self.assertRaises(analyze.AnalyzeError):
            run(plan=plan, res=res)


class Numbers(unittest.TestCase):
    def test_paired_differences_are_first_arm_minus_second_per_pair(self):
        m = run()["metrics"]["human_interventions"]
        self.assertEqual(m["diffs"], [-2, -2])
        self.assertEqual(m["median_diff"], -2)
        self.assertEqual(m["n_pairs"], 2)

    def test_interval_comes_from_the_recorded_seed_and_is_reproducible(self):
        a = run(seed=5)["metrics"]["wall_s"]
        b = run(seed=5)["metrics"]["wall_s"]
        self.assertEqual(a, b)
        self.assertEqual(a["seed"], 5)
        lo, hi = a["ci95"]
        self.assertLessEqual(lo, a["median_diff"])
        self.assertLessEqual(a["median_diff"], hi)

    def test_interval_is_the_bootstrap_of_the_paired_differences_with_stats_py(self):
        out = run(seed=11, resamples=500)["metrics"]["cost_usd"]
        self.assertEqual(tuple(out["ci95"]), (-1.0, -1.0))  # every difference is -1.0
        self.assertEqual(out["resamples"], 500)
        diffs = [3, 1, 2, 5]
        rng = random.Random(2)
        meds = sorted(stats.median([diffs[rng.randrange(4)] for _ in range(4)]) for _ in range(200))
        want = (stats.quantile(meds, 0.025), stats.quantile(meds, 0.975))
        self.assertEqual(tuple(analyze.paired_median_ci(diffs, resamples=200, seed=2)), want)

    def test_completion_counts_discordant_pairs_and_wilson_intervals(self):
        plan = plan4()
        res = results(plan, k=dict(K, completed=1), c=dict(C, completed=0))
        out = run(plan=plan, res=res)["completion"]
        self.assertEqual((out["first_only"], out["second_only"], out["both"], out["neither"]), (2, 0, 0, 0))
        self.assertEqual(out["by_arm"][ARMS[0]]["k"], 2)
        self.assertEqual(out["by_arm"][ARMS[1]]["k"], 0)
        self.assertEqual(len(out["by_arm"][ARMS[0]]["wilson95"]), 2)
        self.assertEqual(tuple(out["by_arm"][ARMS[0]]["wilson95"]), stats.wilson(2, 2))

    def test_missing_metric_drops_that_pair_for_that_metric_only(self):
        plan = plan4()
        res = results(plan)
        res["rows"][0]["cost_usd"] = None
        out = run(plan=plan, res=res)
        self.assertEqual(out["metrics"]["cost_usd"]["n_pairs"], 1)
        self.assertEqual(out["metrics"]["cost_usd"]["dropped_pairs"], 1)
        self.assertEqual(out["metrics"]["wall_s"]["n_pairs"], 2)

    def test_review_findings_are_unblinded_only_through_the_key(self):
        plan = plan4()
        k, r = key_and_reviews(plan, findings={ARMS[0]: 1, ARMS[1]: 4})
        out = analyze.analyze(plan, SHA, results(plan), k, r)
        self.assertEqual(out["metrics"]["review_findings"]["diffs"], [-3, -3])

    def test_wording_is_directional_and_carries_n_and_no_threshold(self):
        out = run()
        self.assertEqual(out["label"], "directional only")
        self.assertIn("2 pairs", out["limits"])
        txt = json.dumps(out).lower()
        for word in ("significant", "p <", "p<", "threshold", "passed"):
            self.assertNotIn(word, txt)

    def test_report_text_states_label_seed_and_n(self):
        text = analyze.render(run(seed=8))
        self.assertIn("directional only", text)
        self.assertIn("seed 8", text)
        self.assertIn("2 pairs", text)


class Cli(unittest.TestCase):
    def test_cli_writes_json_and_exits_2_when_unblinded(self):
        plan = plan4()
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "plan.json")
            digest = pair.write_plan(plan, p)
            res = results(plan)
            res["plan_sha256"] = digest
            k, r = key_and_reviews(plan)
            k["plan_sha256"] = digest
            paths = {}
            for name, obj in (("results", res), ("key", k), ("reviews", r)):
                paths[name] = os.path.join(d, name + ".json")
                json.dump(obj, open(paths[name], "w"))
            out = os.path.join(d, "out.json")
            args = ["--plan", p, "--results", paths["results"], "--key", paths["key"], "--reviews", paths["reviews"],
                    "--seed", "1", "--out", out]
            self.assertEqual(analyze.main(args), 0)
            self.assertEqual(json.load(open(out))["label"], "directional only")
            r["blinded"] = False
            json.dump(r, open(paths["reviews"], "w"))
            os.remove(out)
            self.assertEqual(analyze.main(args), 2)
            self.assertFalse(os.path.exists(out))


if __name__ == "__main__":
    unittest.main()
