"""Sonnet 5.5 is the second model (#1464, owner decision 2026-12-17): its price rows, the older Sonnet rows kept apart, and a
cost ratio weighted by the recorded token mix because its prices do not scale evenly from Haiku 4.5. No model, nothing spent."""
import json
import os
import unittest

from helpers import BENCH  # noqa: F401
import m0_cost
import runcli
import streams

MODEL = "claude-sonnet-5-5"


def table():
    return streams.load_prices()["per_mtok"]


def usd(model, **usage):
    ev = {"type": "assistant", "message": {"id": "m1", "model": model, "usage": usage, "content": []}}
    return streams.parse_stream([json.dumps(ev)])["cost_usd"]


class Prices(unittest.TestCase):
    def test_sonnet_5_5_row_is_the_provider_list(self):
        self.assertEqual(streams.price_row(MODEL, table()),
                         {"input": 2.0, "output": 10.0, "cache_read": 0.1, "cache_creation": 2.5, "cache_creation_1h": 4.0})

    def test_sonnet_4_keeps_its_own_prices(self):
        for model in ("claude-sonnet-4-6", "claude-sonnet-4-5-20250929"):
            row = streams.price_row(model, table())
            self.assertEqual((row["input"], row["output"], row["cache_read"]), (3.0, 15.0, 0.3), model)

    def test_no_long_prompt_tier(self):
        self.assertAlmostEqual(usd(MODEL, input_tokens=500000), 1.0, places=12)

    def test_one_hour_writes_are_priced_apart(self):
        got = usd(MODEL, cache_creation_input_tokens=3000,
                  cache_creation={"ephemeral_5m_input_tokens": 1000, "ephemeral_1h_input_tokens": 2000})
        self.assertAlmostEqual(got, (1000 * 2.5 + 2000 * 4.0) / 1e6, places=12)


class Ratio(unittest.TestCase):
    def mix(self):
        with open(os.path.join(m0_cost.HERE, "cost_model.json"), encoding="utf-8") as f:
            return json.load(f)["token_mix"]

    def test_the_ratio_is_the_cost_of_the_recorded_mix(self):
        m = self.mix()
        new = m["input"] * 2 + m["output"] * 10 + m["cache_read"] * 0.1 + m["cache_creation_1h"] * 4
        old = m["input"] * 1 + m["output"] * 5 + m["cache_read"] * 0.1 + m["cache_creation_1h"] * 2
        self.assertAlmostEqual(m0_cost.price_ratio("sonnet"), new / old)
        self.assertAlmostEqual(m0_cost.cost_ratio("sonnet"), 1.3 * new / old)

    def test_the_dry_run_uses_the_same_ratios(self):
        cm = runcli.load_cost_model()
        self.assertAlmostEqual(runcli.model_ratio(MODEL, cm), m0_cost.cost_ratio("sonnet"))
        self.assertAlmostEqual(runcli.model_ratio("claude-sonnet-4-6", cm), 3.0)
        self.assertAlmostEqual(m0_cost.cost_ratio("sonnet-4"), 3.0)

    def test_the_table_says_the_ratio_rests_on_the_recorded_mix(self):
        self.assertIn("token mix", m0_cost.render("sonnet"))
        self.assertNotIn("token mix", m0_cost.render("opus"))


if __name__ == "__main__":
    unittest.main()
