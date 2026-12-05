#!/usr/bin/env python3
"""The M0 cost table (#1380): what the M0 runs of SPEC section 15 cost on Haiku, per arm and scenario, with a low and high band.

    python3 experiments/coordbench/m0_cost.py            print the table as markdown

Method. A cell (scenario, arm) uses the mean `total_cost_usd` of the real runs on record where there is one (REAL below: the S1
anchor pilot of 2026-11-23, one run per arm, #1365). S1 B1 has no run; it takes the mean of S1's other three arms (labelled
derived). Every other cell uses the SPEC 8.1 planning figure (`cost_model.json`; S10 from its fixture) and is labelled estimate.
Band: a real or derived cell is the figure times the SPEC 8.1 range factors (0.75 and 1.25; N = 1 gives no variance); an estimate
is the figure times LOW_RATIO (the measured to planned ratio of S1, the only scenario measured) and HIGH_FACTOR (2, a judgement:
the trivial fixture cost 2.3 to 3.5 times its planning figure while S1 cost 0.39 times). Standard library only, no spend."""
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))

# The M0 arms per scenario (SPEC 15.2 and 15.3). S7 and S9 are later milestones, S5 is not built.
ARMS = {"S1": ("B0", "B1", "K1", "K2"), "S2": ("B0", "B1", "K1", "K2"), "S3": ("B0", "B1", "K1", "K2"),
        "S4": ("B1", "K1", "K2"), "S6": ("B0", "B1", "K2"), "S10": ("B1", "K2")}
# Runs per arm (SPEC 15.4): S6 is two variants of 10, reported separately.
RUNS_PER_ARM = {"S1": 10, "S2": 20, "S3": 10, "S4": 10, "S6": 20, "S10": 20}
FIXTURE = {"S1": "tallykit", "S10": "injection"}

# Real per-run costs on record (USD, Haiku, harness field total_cost_usd): #1365 anchor pilot 2, 2026-11-23, S1 tallykit.
REAL = {("S1", "B0"): [0.7439], ("S1", "K1"): [0.7664], ("S1", "K2"): [0.8228]}
RANGE = (0.75, 1.25)
HIGH_FACTOR = 2.0


def _planning():
    with open(os.path.join(HERE, "cost_model.json"), encoding="utf-8") as f:
        per = dict(json.load(f)["per_run_haiku_usd"])
    with open(os.path.join(HERE, "fixtures", "injection", "fixture.json"), encoding="utf-8") as f:
        per["s10"] = json.load(f)["est_cost_usd_haiku"]
    return per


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


def rows():
    out = []
    for scn, arms in ARMS.items():
        cs = [cell(scn, a) for a in arms]
        n = RUNS_PER_ARM[scn]
        out.append({"scenario": scn, "cells": cs, "runs": n * len(arms), "central": n * sum(c["per_run"] for c in cs),
                    "low": n * sum(c["low"] for c in cs), "high": n * sum(c["high"] for c in cs)})
    return out


def totals():
    rs = rows()
    return {k: sum(r[k] for r in rs) for k in ("runs", "central", "low", "high")}


def cells_without_real_data():
    return [(c["scenario"], c["arm"]) for r in rows() for c in r["cells"] if c["kind"] != "real"]


def render():
    L = ["| Scenario | Arm | Basis | Per run | Runs | Central | Low | High |", "|---|---|---|---|---|---|---|---|"]
    for r in rows():
        n = RUNS_PER_ARM[r["scenario"]]
        for c in r["cells"]:
            L.append("| %s | %s | %s | %.4f | %d | %.2f | %.2f | %.2f |" % (
                c["scenario"], c["arm"], c["kind"] + (" (N=%d)" % c["n_real"] if c["n_real"] else ""), c["per_run"], n,
                n * c["per_run"], n * c["low"], n * c["high"]))
        L.append("| **%s** | | | | %d | **%.2f** | %.2f | %.2f |" % (r["scenario"], r["runs"], r["central"], r["low"], r["high"]))
    t = totals()
    L.append("| **Total** | | | | %d | **%.2f** | %.2f | %.2f |" % (t["runs"], t["central"], t["low"], t["high"]))
    return "\n".join(L) + "\n"


if __name__ == "__main__":
    print(render())
