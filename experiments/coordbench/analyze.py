#!/usr/bin/env python3
"""Paired analysis of the real-work replication (#1465). It refuses to run unblinded.

    python3 experiments/coordbench/analyze.py --plan PLAN.json --results RESULTS.json --key KEY.json --reviews REVIEWS.json
                                              --seed N [--resamples R] [--out OUT.json]

PLAN.json is pair.py's plan. RESULTS.json is {"schema": 1, "plan_sha256": HASH, "rows": [{"ticket", "arm", "completed",
"human_interventions", "merge_conflicts", "rework_commits", "wall_s", "cost_usd"}]}, one row per planned ticket (a metric may be
null: that pair is then left out of that metric only and counted as dropped). KEY.json is blind.py's key. REVIEWS.json is the
blinded reviewer's file {"schema": 1, "blinded": true, "reviews": [{"packet", "findings", "notes"}]}.

It refuses (exit 2, nothing written) unless: the reviews attest `"blinded": true`; every packet of the key has exactly one review
and no review is for an unknown packet; no review text names an arm or a ticket number (a reviewer who wrote one saw the key or
the plan); and the results and the key were made under this plan (the sha256 of the plan file matches). The key is used only here,
after the review, to turn packets back into tickets and arms.

For each metric, the unit is the pair: the difference is the value of the ticket in the first arm minus the value of the ticket in
the second arm, from the pair's two tickets (they differ, matched by size, so a difference is not an effect of the arm alone).
The report gives the median difference and a seeded percentile bootstrap interval of the pair differences (resampling pairs, with
stats.py's median and quantile), with the seed and the number of resamples recorded. Completion gives the discordant-pair counts and
a Wilson interval per arm (stats.wilson). No test of significance and no pass level is invented: with so few pairs the result is
labelled "directional only". Standard library only; no model call."""
import argparse
import json
import math
import os
import random
import re
import sys

import pair
import stats

SCHEMA = 1
LABEL = "directional only"
DEFAULT_RESAMPLES = 10000
COUNT_METRICS = ("human_interventions", "merge_conflicts", "rework_commits", "wall_s", "cost_usd")
ROW_METRICS = ("completed",) + COUNT_METRICS


class AnalyzeError(Exception):
    pass


class Unblinded(AnalyzeError):
    pass


def paired_median_ci(diffs, resamples=DEFAULT_RESAMPLES, seed=0, alpha=0.05):
    """Percentile bootstrap interval for the median of the pair differences: resample the pairs with replacement."""
    if not diffs:
        return (None, None)
    rng = random.Random(seed)
    n = len(diffs)
    meds = [stats.median([diffs[rng.randrange(n)] for _ in range(n)]) for _ in range(resamples)]
    return (stats.quantile(meds, alpha / 2), stats.quantile(meds, 1 - alpha / 2))


def _number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool) and math.isfinite(v)


def _check_plans(plan, plan_sha, results, key):
    pair.check_plan(plan)
    if results.get("plan_sha256") != plan_sha:
        raise AnalyzeError("the results were not made under this plan (plan_sha256 differs)")
    if key.get("plan_sha256") != plan_sha:
        raise AnalyzeError("the key was not made under this plan (plan_sha256 differs)")


def _check_blinded(plan, key, reviews):
    if reviews.get("blinded") is not True:
        raise Unblinded("the reviews do not attest blinded: true; refusing to analyse an unblinded review")
    revs = reviews.get("reviews")
    packets = key.get("packets", {})
    if not isinstance(revs, list) or not revs:
        raise Unblinded("there are no reviews")
    ids = [r.get("packet") for r in revs]
    unknown = sorted(set(map(str, ids)) - set(packets))
    if unknown:
        raise Unblinded("reviews of unknown packets: %s" % ", ".join(unknown))
    if len(set(ids)) != len(ids) or set(ids) != set(packets):
        raise Unblinded("every packet needs exactly one review (have %d reviews for %d packets)" % (len(ids), len(packets)))
    tickets = [str(t["number"]) for p in plan["pairs"] for t in p["tickets"]]
    for r in revs:
        text = json.dumps({k: v for k, v in r.items() if k != "packet"}).lower()
        for arm in plan["arms"]:
            if arm.lower() in text:
                raise Unblinded("review of %s names the arm %r: the reviewer was not blind" % (r["packet"], arm))
        for t in tickets:
            if re.search(r"(?<!\d)%s(?!\d)" % re.escape(t), text):
                raise Unblinded("review of %s names ticket %s: the reviewer may have seen the plan" % (r["packet"], t))
        if not _number(r.get("findings")) or r["findings"] < 0:
            raise AnalyzeError("review of %s needs a findings count of zero or more" % r["packet"])


def _rows(plan, results, key, reviews):
    arm_of = {t["number"]: t["arm"] for p in plan["pairs"] for t in p["tickets"]}
    rows = {}
    for r in results.get("rows", []):
        t = r.get("ticket")
        if t not in arm_of:
            raise AnalyzeError("a result row is for ticket %r, which is not in the plan" % (t,))
        if r.get("arm") != arm_of[t]:
            raise AnalyzeError("the row for ticket %s says arm %r, the plan says %r" % (t, r.get("arm"), arm_of[t]))
        if t in rows:
            raise AnalyzeError("two result rows for ticket %s" % t)
        row = {}
        for m in ROW_METRICS:
            v = r.get(m)
            if isinstance(v, bool) and m == "completed":
                v = int(v)
            if v is not None and not _number(v):
                raise AnalyzeError("ticket %s: %s must be a number or null, got %r" % (t, m, v))
            row[m] = v
        rows[t] = row
    missing = sorted(set(arm_of) - set(rows))
    if missing:
        raise AnalyzeError("no result row for ticket(s) %s" % ", ".join(map(str, missing)))
    found = {key["packets"][r["packet"]]["ticket"]: r["findings"] for r in reviews["reviews"]}
    for t, row in rows.items():
        row["review_findings"] = found.get(t)
    return rows


def _metric(plan, rows, name, seed, resamples):
    first, second = plan["arms"]
    diffs, dropped = [], 0
    for p in plan["pairs"]:
        by = {t["arm"]: rows[t["number"]][name] for t in p["tickets"]}
        if by[first] is None or by[second] is None:
            dropped += 1
        else:
            diffs.append(by[first] - by[second])
    lo, hi = paired_median_ci(diffs, resamples, seed)
    return {"n_pairs": len(diffs), "dropped_pairs": dropped, "diffs": diffs, "median_diff": stats.median(diffs),
            "ci95": [lo, hi], "seed": seed, "resamples": resamples}


def _completion(plan, rows):
    first, second = plan["arms"]
    c = {"first_only": 0, "second_only": 0, "both": 0, "neither": 0}
    k, n, dropped = {first: 0, second: 0}, 0, 0
    for p in plan["pairs"]:
        by = {t["arm"]: rows[t["number"]]["completed"] for t in p["tickets"]}
        if by[first] is None or by[second] is None:
            dropped += 1
            continue
        n += 1
        a, b = bool(by[first]), bool(by[second])
        c["both" if a and b else "first_only" if a else "second_only" if b else "neither"] += 1
        k[first] += a
        k[second] += b
    c["by_arm"] = {arm: {"k": k[arm], "n": n, "wilson95": list(stats.wilson(k[arm], n))} for arm in (first, second)}
    c["n_pairs"], c["dropped_pairs"] = n, dropped
    return c


def analyze(plan, plan_sha, results, key, reviews, seed=0, resamples=DEFAULT_RESAMPLES):
    if not isinstance(seed, int) or isinstance(seed, bool):
        raise AnalyzeError("the seed must be an integer and is recorded")
    _check_plans(plan, plan_sha, results, key)
    _check_blinded(plan, key, reviews)
    rows = _rows(plan, results, key, reviews)
    n = len(plan["pairs"])
    metrics = {m: _metric(plan, rows, m, seed, resamples) for m in COUNT_METRICS + ("review_findings",)}
    return {"schema": SCHEMA, "label": LABEL, "plan_sha256": plan_sha, "arms": plan["arms"], "plan_seed": plan["seed"],
            "direction": "difference = %s minus %s, per pair" % tuple(plan["arms"]), "n_pairs": n, "seed": seed,
            "resamples": resamples, "completion": _completion(plan, rows), "metrics": metrics,
            "limits": "%d pairs: the intervals are wide and the result is %s. The two tickets of a pair differ, one reviewer "
                      "read the diffs, one model family and one setup were used, and the klatch arm is a different setup, "
                      "not only the presence of klatch." % (n, LABEL)}


def _f(v):
    return "n/a" if v is None else ("%.3g" % v)


def render(out):
    first, second = out["arms"]
    lines = ["Real-work replication, paired analysis (%s)" % out["label"], out["direction"],
             "%d pairs; bootstrap seed %d, %d resamples; plan seed %s" % (out["n_pairs"], out["seed"], out["resamples"],
                                                                         out["plan_seed"]), ""]
    c = out["completion"]
    lines.append("completed with passing gates: %s %d/%d (Wilson 95%% %s to %s), %s %d/%d (%s to %s); only %s %d, only %s %d, both %d, neither %d"
                 % (first, c["by_arm"][first]["k"], c["by_arm"][first]["n"], _f(c["by_arm"][first]["wilson95"][0]),
                    _f(c["by_arm"][first]["wilson95"][1]), second, c["by_arm"][second]["k"], c["by_arm"][second]["n"],
                    _f(c["by_arm"][second]["wilson95"][0]), _f(c["by_arm"][second]["wilson95"][1]), first, c["first_only"],
                    second, c["second_only"], c["both"], c["neither"]))
    for name, m in out["metrics"].items():
        lines.append("%s: median pair difference %s, bootstrap 95%% %s to %s (%d pairs used, %d dropped)"
                     % (name, _f(m["median_diff"]), _f(m["ci95"][0]), _f(m["ci95"][1]), m["n_pairs"], m["dropped_pairs"]))
    return "\n".join(lines + ["", out["limits"], ""])


def _load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def main(argv=None):
    ap = argparse.ArgumentParser(description="paired analysis of the real-work replication; refuses to run unblinded")
    for name in ("plan", "results", "key", "reviews"):
        ap.add_argument("--" + name, required=True)
    ap.add_argument("--seed", type=int, required=True)
    ap.add_argument("--resamples", type=int, default=DEFAULT_RESAMPLES)
    ap.add_argument("--out")
    a = ap.parse_args(argv)
    try:
        out = analyze(_load(a.plan), pair.plan_sha256(a.plan), _load(a.results), _load(a.key), _load(a.reviews), a.seed,
                      a.resamples)
        if a.out:
            fd = os.open(a.out, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
            with os.fdopen(fd, "w", encoding="utf-8") as f:
                json.dump(out, f, indent=2, sort_keys=True)
                f.write("\n")
    except (AnalyzeError, pair.PairError, OSError, ValueError, KeyError) as e:
        print("analyze.py: refusing: %s" % e, file=sys.stderr)
        return 2
    print(render(out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
