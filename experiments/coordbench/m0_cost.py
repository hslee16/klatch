#!/usr/bin/env python3
"""The M0 cost table (#1380): what the M0 runs of SPEC section 15 cost on Haiku 5.5, per arm and scenario, with a low and high band.

    python3 experiments/coordbench/m0_cost.py            print the table as markdown
    python3 experiments/coordbench/m0_cost.py --model sonnet --budget 500   priced for another model (#1464)

Method. Every figure is first worked out on Haiku 4.5, the model of the runs on record, then converted by `cost_ratio`
(price ratio times token ratio). A cell (scenario, arm) uses the mean `total_cost_usd` of the real runs on record where there is one (REAL below: the S1
anchor pilot of 2026-11-23, one run per arm, and the S4 B1 pilot of 2026-12-06, one run, #1365). S1 B1 has no run; it takes the mean of S1's other three arms (labelled
derived). Every other cell uses the SPEC 8.1 planning figure (`cost_model.json`; S10 from its fixture) and is labelled estimate.
Band: a real or derived cell is the figure times the SPEC 8.1 range factors (0.75 and 1.25; N = 1 gives no variance); an estimate
is the figure times LOW_RATIO (the measured to planned ratio of S1, the only scenario measured) and HIGH_FACTOR (2, a judgement:
the trivial fixture cost 2.3 to 3.5 times its planning figure while S1 cost 0.39 times). Standard library only, no spend."""
import argparse
import json
import math
import os
import sys

import stats

HERE = os.path.dirname(os.path.abspath(__file__))

# The M0 arms per scenario (SPEC 15.2 and 15.3). S7 and S9 are later milestones, S5 is not built.
ARMS = {"S1": ("B0", "B1", "K1", "K2"), "S2": ("B0", "B1", "K1", "K2"), "S3": ("B0", "B1", "K1", "K2"),
        "S4": ("B1", "K1", "K2"), "S6": ("B0", "B1", "K2"), "S10": ("B1", "K2")}
# Runs per arm (SPEC 15.4): S6 is two variants of 10, reported separately.
RUNS_PER_ARM = {"S1": 10, "S2": 20, "S3": 10, "S4": 10, "S6": 20, "S10": 20}
FIXTURE = {"S1": "tallykit", "S10": "injection"}

# Real per-run costs on record (USD, Haiku 4.5, harness field total_cost_usd): #1365 anchor pilot 2, 2026-11-23, S1 tallykit.
REAL = {("S1", "B0"): [0.7439], ("S1", "K1"): [0.7664], ("S1", "K2"): [0.8228],
        # S4 B1 pilot of 2026-12-06 (#1365): one run, subscription mode, so this is an estimate from API prices, not a bill.
        ("S4", "B1"): [0.6466]}
RANGE = (0.75, 1.25)
HIGH_FACTOR = 2.0


def _planning():
    with open(os.path.join(HERE, "cost_model.json"), encoding="utf-8") as f:
        per = dict(json.load(f)["per_run_haiku_usd"])
    with open(os.path.join(HERE, "fixtures", "injection", "fixture.json"), encoding="utf-8") as f:
        per["s10"] = json.load(f)["est_cost_usd_haiku"]
    return per


class UnpricedModel(ValueError):
    """The model has no usable row in prices.json; a price is never guessed."""


PRICE_FIELDS = ("input", "output", "cache_read", "cache_creation")


BASIS = "haiku-4-5"  # the model the recorded runs and the SPEC 8.1 planning figures are priced on


def cost_ratio(model):
    """What a run costs on `model` over what it costs on the basis (Haiku 4.5): the price ratio from prices.json times the
    token ratio of cost_model.json (the 5.5 models count about 30 percent more tokens for the same text; 1 where none is listed)."""
    with open(os.path.join(HERE, "cost_model.json"), encoding="utf-8") as f:
        tokens = json.load(f)["token_ratio"]
    return price_ratio(model) * tokens.get(model, 1.0)


def _mix_ratio(mix, row, base):
    """The cost of the token mix on `row` over its cost on `base`; None unless both rows price every kind of token in it."""
    if not mix or any(not row.get(k) or not base.get(k) for k in mix):
        return None
    return sum(n * row[k] for k, n in mix.items()) / sum(n * base[k] for k, n in mix.items())


def price_ratio(model, prices=None, mix=None):
    """The price of `model` over the price of Haiku 4.5, from prices.json (#1464). It is a ratio only when every price field gives
    the same figure. Where they disagree the ratio depends on the token mix, and it is the cost of the recorded mix (`token_mix` of
    cost_model.json) on the model over its cost on Haiku 4.5. A model with no row, a zero or missing price, or disagreeing
    fields that the mix cannot weigh (no mix, or a row without a price for one of its kinds) is refused instead of estimated."""
    if prices is None:
        if mix is None:
            with open(os.path.join(HERE, "cost_model.json"), encoding="utf-8") as f:
                mix = json.load(f).get("token_mix")
        with open(os.path.join(HERE, "prices.json"), encoding="utf-8") as f:
            prices = json.load(f)
    table = prices["per_mtok"]
    row, base = table.get(model), table.get(BASIS)
    if not model or not row or not base:
        raise UnpricedModel("no price for model %r in prices.json (priced: %s)" % (
            model, ", ".join(sorted(m for m in table if m != "fake"))))
    ratios = set()
    for k in PRICE_FIELDS:
        a, b = row.get(k), base.get(k)
        if not isinstance(a, (int, float)) or not isinstance(b, (int, float)) or a <= 0 or b <= 0:
            raise UnpricedModel("no price for model %r: field %s is missing or not positive in prices.json" % (model, k))
        ratios.add(round(a / b, 9))
    if len(ratios) != 1:
        weighted = _mix_ratio(mix, row, base)
        if weighted:
            return weighted
        raise UnpricedModel("model %r has price fields that scale differently from Haiku 4.5 (%s); a single ratio would depend on "
                            "an unmeasured token mix" % (model, ", ".join(str(r) for r in sorted(ratios))))
    return ratios.pop()


def _mean(xs):
    return sum(xs) / len(xs)


def low_ratio():
    """Measured S1 cost over its planning figure."""
    s1 = [x for (s, _), v in REAL.items() if s == "S1" for x in v]
    return _mean(s1) / _planning()["s1"]


def cell(scn, arm):
    runs = REAL.get((scn, arm))
    if runs:
        per, kind = _mean(runs), "real"
    elif scn == "S1":
        per, kind = _mean([x for (s, _), v in REAL.items() if s == "S1" for x in v]), "derived"
    else:
        per, kind = _planning()[scn.lower()], "estimate"
    lo, hi = (low_ratio(), HIGH_FACTOR) if kind == "estimate" else RANGE
    return {"scenario": scn, "arm": arm, "kind": kind, "per_run": per, "n_real": len(runs or []), "low": per * lo,
            "high": per * hi}


def rows(model="haiku"):
    k = cost_ratio(model)
    out = []
    for scn, arms in ARMS.items():
        cs = [dict(c, per_run=c["per_run"] * k, low=c["low"] * k, high=c["high"] * k) for c in (cell(scn, a) for a in arms)]
        n = RUNS_PER_ARM[scn]
        out.append({"scenario": scn, "cells": cs, "runs": n * len(arms), "central": n * sum(c["per_run"] for c in cs),
                    "low": n * sum(c["low"] for c in cs), "high": n * sum(c["high"] for c in cs)})
    return out


def totals(model="haiku"):
    rs = rows(model)
    return {k: sum(r[k] for r in rs) for k in ("runs", "central", "low", "high")}


def cells_without_real_data():
    return [(c["scenario"], c["arm"]) for r in rows() for c in r["cells"] if c["kind"] != "real"]


def n_for_budget(model, budget):
    """Runs per arm, the same N in every cell, whose central cost fits `budget` USD for `model` (0 when not even one does)."""
    per_arm_n = sum(c["per_run"] for r in rows(model) for c in r["cells"])
    return int(math.floor(budget / per_arm_n + 1e-9))


def _scales_unevenly(model):
    with open(os.path.join(HERE, "prices.json"), encoding="utf-8") as f:
        table = json.load(f)["per_mtok"]
    return len({round(table[model][k] / table[BASIS][k], 9) for k in PRICE_FIELDS}) > 1


def _model_lines(model, budget):
    k = cost_ratio(model)
    L = ["Model **%s**: every figure below is the Haiku 4.5 figure (real runs and SPEC 8.1) times %s: the price of %s over Haiku "
         "4.5 in prices.json (%g) times its token ratio in cost_model.json (%g). Apart from that ratio the same tokens per run as "
         "on Haiku 4.5 are assumed; no run of this model is in these figures, so measure with a pilot."
         % (model, round(k, 9), model, round(price_ratio(model), 9), round(k / price_ratio(model), 9))]
    if _scales_unevenly(model):
        L.append("The prices of this model do not all scale by one figure, so its price ratio is weighted by the token mix of "
                 "the recorded Haiku 4.5 runs (`token_mix` in cost_model.json). More output or fewer cache reads raise it.")
    if budget is not None:
        n = n_for_budget(model, budget)
        L.append("Budget %.2f USD: %d runs per arm fit at the central estimate (same N in every scenario and arm of this table)."
                 % (budget, n))
    return L + [""]


def _detectable_lines(model, budget):
    ns = sorted(set(RUNS_PER_ARM.values()))
    if budget is not None and n_for_budget(model, budget) > 0:
        ns = sorted(set(ns) | {n_for_budget(model, budget)})
    return ["", "### Detectable effect", "", stats.detectable_table(ns, [0.2, 0.5, 0.8]),
            "S6 plans 20 per arm as two variants of 10 reported separately; read its row at 10.", ""]


def render(model="haiku", budget=None):
    extra = model != "haiku" or budget is not None
    head = _model_lines(model, budget)
    L = head + ["| Scenario | Arm | Basis | Per run | Runs | Central | Low | High |", "|---|---|---|---|---|---|---|---|"]
    for r in rows(model):
        n = RUNS_PER_ARM[r["scenario"]]
        for c in r["cells"]:
            L.append("| %s | %s | %s | %.4f | %d | %.2f | %.2f | %.2f |" % (
                c["scenario"], c["arm"], c["kind"] + (" (N=%d)" % c["n_real"] if c["n_real"] else ""), c["per_run"], n,
                n * c["per_run"], n * c["low"], n * c["high"]))
        L.append("| **%s** | | | | %d | **%.2f** | %.2f | %.2f |" % (r["scenario"], r["runs"], r["central"], r["low"], r["high"]))
    t = totals(model)
    L.append("| **Total** | | | | %d | **%.2f** | %.2f | %.2f |" % (t["runs"], t["central"], t["low"], t["high"]))
    text = "\n".join(L) + "\n"
    return text + "\n".join(_detectable_lines(model, budget)) if extra else text


def main(argv=None):
    p = argparse.ArgumentParser(description="Print the M0 cost table (#1380), optionally priced for another model (#1464).")
    p.add_argument("--model", default="haiku", help="a model with a row in prices.json (default haiku)")
    p.add_argument("--budget", type=float, help="USD; also print the runs per arm that fit it")
    a = p.parse_args(argv)
    try:
        print(render(a.model, a.budget))
    except UnpricedModel as e:
        print("m0_cost.py: %s" % e, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
