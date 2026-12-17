"""M0 runs on Haiku 5.5 (#1380, owner decision 2026-12-17): the pinned id, the price rows with the over-100k tier and the
1 hour cache write, and the cost conversion from the Haiku 4.5 figures. Pure arithmetic and parsing, nothing spent."""
import json
import os
import unittest

from helpers import BENCH  # noqa: F401
import m0_cost
import m0_plan
import runcli
import streams

MODEL = "claude-haiku-5-5"
OLD = "claude-haiku-4-5-20251001"


def row(model):
    return streams.price_row(model, streams.load_prices()["per_mtok"])


def one_request(model, **usage):
    ev = {"type": "assistant", "message": {"id": "m1", "model": model, "usage": usage, "content": []}}
    return streams.parse_stream([json.dumps(ev)])["cost_usd"]


class Pin(unittest.TestCase):
    def test_the_plan_and_spec_15_name_the_same_undated_id(self):
        self.assertEqual(m0_plan.MODEL, MODEL)
        with open(os.path.join(BENCH, "SPEC.md"), encoding="utf-8") as f:
            text = f.read()
        s15 = text[text.index("\n## 15. "):text.index("\n## 16. ")]
        self.assertIn("Model: Haiku 5.5, pinned to the id `%s`" % MODEL, s15)
        self.assertIn("### 15.10 Pilot checks to repeat", s15)


class Prices(unittest.TestCase):
    def test_the_two_haiku_rows(self):
        r = row(MODEL)
        self.assertEqual([r[k] for k in ("input", "output", "cache_read", "cache_creation", "cache_creation_1h")],
                         [0.10, 0.50, 0.01, 0.125, 0.20])
        self.assertEqual(r["long_context"], {"over_prompt_tokens": 100000, "input": 0.50, "output": 2.50, "cache_read": 0.05,
                                             "cache_creation": 0.625, "cache_creation_1h": 1.00})
        self.assertEqual(row(OLD), {"input": 1.0, "output": 5.0, "cache_read": 0.1, "cache_creation": 1.25, "cache_creation_1h": 2.0})

    def test_up_to_100k_prompt_tokens_is_the_low_tier(self):
        got = one_request(MODEL, input_tokens=10000, cache_read_input_tokens=80000, cache_creation_input_tokens=10000,
                          output_tokens=1000)
        self.assertAlmostEqual(got, (10000 * .10 + 80000 * .01 + 10000 * .125 + 1000 * .50) / 1e6, places=12)

    def test_one_token_over_100k_prices_the_whole_request_at_the_high_tier(self):
        # the prompt length counts cache reads and writes; the output is priced by the tier too
        got = one_request(MODEL, input_tokens=10001, cache_read_input_tokens=80000, cache_creation_input_tokens=10000,
                          output_tokens=1000)
        self.assertAlmostEqual(got, (10001 * .50 + 80000 * .05 + 10000 * .625 + 1000 * 2.50) / 1e6, places=12)

    def test_the_tier_is_per_request_not_per_run(self):
        evs = [json.dumps({"type": "assistant", "message": {"id": i, "model": MODEL, "content": [],
                                                            "usage": {"input_tokens": 60000}}}) for i in ("a", "b")]
        self.assertAlmostEqual(streams.parse_stream(evs)["cost_usd"], 120000 * .10 / 1e6, places=12)

    def test_one_hour_cache_writes_have_their_own_price(self):
        got = one_request(MODEL, cache_creation_input_tokens=3000,
                          cache_creation={"ephemeral_5m_input_tokens": 1000, "ephemeral_1h_input_tokens": 2000})
        self.assertAlmostEqual(got, (1000 * .125 + 2000 * .20) / 1e6, places=12)

    def test_a_row_without_a_one_hour_price_is_unchanged(self):
        got = one_request("claude-sonnet-4-6", cache_creation_input_tokens=3000,
                          cache_creation={"ephemeral_5m_input_tokens": 1000, "ephemeral_1h_input_tokens": 2000})
        self.assertAlmostEqual(got, 3000 * 3.75 / 1e6, places=12)


class Estimate(unittest.TestCase):
    def test_ratio_is_the_price_ratio_times_the_tokenizer_ratio(self):
        self.assertAlmostEqual(m0_cost.price_ratio("haiku"), 0.1)
        self.assertAlmostEqual(m0_cost.cost_ratio("haiku"), 0.13)
        self.assertAlmostEqual(m0_cost.cost_ratio("haiku-4-5"), 1.0)
        self.assertAlmostEqual(m0_cost.cost_ratio("sonnet-4"), 3.0)

    def test_the_dry_run_ratio_tells_the_two_haikus_apart(self):
        cm = runcli.load_cost_model()
        self.assertAlmostEqual(runcli.model_ratio(MODEL, cm), 0.13)
        self.assertAlmostEqual(runcli.model_ratio(OLD, cm), 1.0)

    def test_m0_totals(self):
        old, new = m0_cost.totals("haiku-4-5"), m0_cost.totals()
        for k in ("central", "low", "high"):
            self.assertAlmostEqual(new[k], 0.13 * old[k])
        self.assertEqual("%.2f %.2f %.2f" % (new["central"], new["low"], new["high"]), "25.68 11.75 47.71")

    def test_the_plan_caps_are_scaled_with_the_estimate(self):
        by = {c["record_scenario"]: c for c in m0_plan.commands()}
        self.assertAlmostEqual(by["tallykit"]["per_run_cap_usd"], 0.78)
        self.assertAlmostEqual(by["onefile-shared"]["per_run_cap_usd"], 0.24)  # 0.234 rounded up to a cent
        self.assertAlmostEqual(by["tallykit"]["suite_cap_usd"], 13.0)


if __name__ == "__main__":
    unittest.main()
