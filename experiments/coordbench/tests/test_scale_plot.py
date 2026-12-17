"""The scaling-curve plot of scenario S7 (#1372, scale_plot.py) on fixture records. No model, no spend."""
import contextlib
import io
import json
import os
import tempfile
import unittest
import xml.etree.ElementTree as ET

from helpers import make_record
import scale
import scale_plot

SVG = "{http://www.w3.org/2000/svg}"


def rec(arm, n, run="r1", context=800, units=None, cost=4.0, hook=None, model="fake"):
    units = 2 * n if units is None else units
    r = make_record("scale-n%d" % n, arm, run, units=(2 * n, units), cost=cost, messages=5 * n)
    r["models"]["agent"] = model
    r["metrics"]["coordination_context_tokens"] = context
    r["scenario_metrics"] = {"scale": {"agents": n, "read_context_chars": 0, "hook_context_chars": 0,
                                       "hook_bytes_injected": hook, "max_coord_result_chars": 1000 * n}, "tickets_completed": units // 2}
    return r


def records():
    return [rec("B1", 8, context=800), rec("B1", 16, context=4000), rec("K2", 8, context=600, hook=8000),
            rec("K2", 16, context=1800, hook=40000)]


def points(svg):
    """{(metric, arm, size): value} from the data attributes of the markers."""
    out = {}
    for e in ET.fromstring(svg).iter():
        if e.get("data-arm") and e.get("data-n"):
            out[(e.get("data-metric"), e.get("data-arm"), int(e.get("data-n")))] = (float(e.get("data-value")), e)
    return out


def lines(svg, metric):
    return [e for e in ET.fromstring(svg).iter(SVG + "polyline") if e.get("data-metric") == metric]


class TestRender(unittest.TestCase):
    def test_one_point_per_arm_and_size_with_the_median_of_the_runs(self):
        rs = records() + [rec("B1", 8, "r2", context=1600), rec("B1", 8, "r3", context=2400)]
        p = points(scale_plot.render(scale.scaling(rs)))
        m = "coordination_context_tokens_per_member"
        self.assertEqual(p[(m, "B1", 8)][0], 200.0)
        self.assertEqual(p[(m, "B1", 16)][0], 250.0)
        self.assertEqual(p[(m, "K2", 16)][0], 112.5)
        self.assertIn("3 runs", p[(m, "B1", 8)][1].find(SVG + "title").text)

    def test_more_agents_sit_to_the_right_and_more_cost_sits_higher(self):
        p = points(scale_plot.render(scale.scaling(records())))
        m = "coordination_context_tokens_per_member"
        lo, hi = p[(m, "B1", 8)][1], p[(m, "B1", 16)][1]
        self.assertLess(float(lo.get("data-x")), float(hi.get("data-x")))
        self.assertGreater(float(lo.get("data-y")), float(hi.get("data-y")))

    def test_a_missing_value_is_left_out_and_never_drawn_as_zero(self):
        svg = scale_plot.render(scale.scaling(records()))
        m = "hook_digest_bytes_per_member"
        self.assertEqual({k[1] for k in points(svg) if k[0] == m}, {"K2"})
        self.assertEqual(len(lines(svg, m)), 1)
        self.assertIn("B1: no data", svg)

    def test_a_line_does_not_bridge_a_size_without_data(self):
        rs = [rec("K2", 4, hook=100), rec("K2", 8, hook=None), rec("K2", 16, hook=400)]
        self.assertEqual(lines(scale_plot.render(scale.scaling(rs)), "hook_digest_bytes_per_member"), [])

    def test_a_single_size_has_points_and_no_line(self):
        svg = scale_plot.render(scale.scaling([rec("B1", 8)]))
        self.assertTrue(points(svg))
        self.assertEqual(lines(svg, "coordination_context_tokens_per_member"), [])

    def test_arm_names_are_escaped(self):
        svg = scale_plot.render(scale.scaling([rec('K<2>&"', 8)]))
        self.assertIn('K<2>&"', {k[1] for k in points(svg)})

    def test_arms_with_the_same_value_do_not_hide_each_other(self):
        p = points(scale_plot.render(scale.scaling(records())))
        a, b = p[("messages_per_agent", "B1", 8)], p[("messages_per_agent", "K2", 8)]
        self.assertEqual(a[0], b[0])
        self.assertGreaterEqual(float(b[1].get("data-x")) - float(a[1].get("data-x")), 5)

    def test_an_arm_keeps_its_colour_when_others_are_absent(self):
        m = "coordination_context_tokens_per_member"
        both = points(scale_plot.render(scale.scaling(records())))
        only = points(scale_plot.render(scale.scaling([r for r in records() if r["arm"] == "K2"])))
        self.assertEqual(both[(m, "K2", 8)][1].get("fill"), only[(m, "K2", 8)][1].get("fill"))


class TestMain(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="scale-plot-")
        self.addCleanup(self.tmp.cleanup)
        self.root = self.tmp.name

    def write(self, rs):
        for i, r in enumerate(rs):
            with open(os.path.join(self.root, "%d.json" % i), "w") as f:
                json.dump(r, f)

    def go(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = scale_plot.main([self.root] + list(args))
        return code, out.getvalue(), err.getvalue()

    def read(self, name="scaling.svg"):
        with open(os.path.join(self.root, name), encoding="utf-8") as f:
            return f.read()

    def test_writes_the_svg_into_the_results_directory(self):
        self.write(records())
        code, out, err = self.go()
        self.assertEqual(code, 0, err)
        self.assertIn("scaling.svg", out)
        self.assertEqual({k[0] for k in points(self.read())}, set(scale_plot.DEFAULT_METRICS))

    def test_metric_and_out_choose_the_panels_and_the_file(self):
        self.write(records())
        code, _, err = self.go("--metric", "git_conflicts", "--out", os.path.join(self.root, "c.svg"))
        self.assertEqual(code, 0, err)
        self.assertEqual({k[0] for k in points(self.read("c.svg"))}, {"git_conflicts"})

    def test_an_unknown_metric_is_refused(self):
        self.write(records())
        code, _, err = self.go("--metric", "nonsense")
        self.assertEqual(code, 2)
        self.assertIn("nonsense", err)

    def test_no_scale_records_writes_nothing(self):
        self.write([make_record("trivial")])
        code, _, err = self.go()
        self.assertEqual(code, 2)
        self.assertIn("no scale runs", err)
        self.assertFalse(os.path.exists(os.path.join(self.root, "scaling.svg")))

    def test_models_are_never_pooled(self):
        m = "coordination_context_tokens_per_member"
        self.write([rec("B1", 8, context=800, model="one"), rec("B1", 8, "r2", context=1600, model="two")])
        code, _, err = self.go()
        self.assertEqual(code, 2)
        self.assertIn("one, two", err)
        code, _, err = self.go("--model", "two")
        self.assertEqual(code, 0, err)
        self.assertEqual(points(self.read())[(m, "B1", 8)][0], 200.0)
        self.assertIn("two", self.read())

    def test_an_older_metric_version_is_not_mixed_in(self):
        old = rec("B1", 8, "r0", context=80000)
        new = rec("B1", 8, context=800)
        new["metric_version"] = 2
        self.write([old, new])
        self.assertEqual(self.go()[0], 0)
        self.assertEqual(points(self.read())[("coordination_context_tokens_per_member", "B1", 8)][0], 100.0)


if __name__ == "__main__":
    unittest.main()
