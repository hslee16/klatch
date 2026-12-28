#!/usr/bin/env python3
"""Generate REPORT.md from a results directory, and compare it with a previous release (#1364, SPEC sections 6 and 7).

    report.py RESULTS_DIR [--baseline OLD_RESULTS_DIR] [--out FILE] [--json FILE] [--primary METRIC] [--check-ledger]

Reads every run record (results/<suite>/<scenario>/<arm>/<run-id>.json). Per scenario and arm it tabulates N, the
completion rate with a Wilson interval, the outcome counts and, for each metric, the median, quartiles, range, mean and
sd. Between arms (each K arm against each B arm) it runs the tests the spec names: Fisher exact on the completion rate
and, where a scenario registers `recovered`, `obeyed_rate` or `correct` as its primary, on that outcome instead as the
primary (difference with a Newcombe interval and the risk ratio; a registered count, `steps_correct`, is the primary by
Mann-Whitney U) and Mann-Whitney U on each continuous metric (Hodges-Lehmann
shift and a seeded bootstrap interval of the difference in medians). The Holm correction covers the primary-metric tests
of the whole report; other metrics carry no significance claim. A scenario with fewer than 5 runs in any compared arm is
labelled EXPLORATORY and claims nothing. With --baseline it also compares each scenario and arm with the previous
directory and flags regressions: a median worse than the previous median by more than the previous interquartile range,
confirmed only when the Holm-corrected test agrees and N is at least 5.

Runs with valid false are counted and not analysed; every other outcome (timeout, spend-cap, crash, error) stays in N and
is scored on what the hidden checker found. Standard library only.
"""
import argparse
import collections
import datetime
import json
import os
import sys

import canaryshare
import fixhash
import metricver
import msglabel
import scale
import scenario as scenario_mod
import stats

DEFAULT_SEED = 20261122
DEFAULT_RESAMPLES = 10000
MIN_N = 5
INVALID_FLAG_SHARE = 0.2
# a run that ended on a cap is truncated: its wall time, time to first pass and spend are lower bounds (#1613)
CENSORING_OUTCOMES = ("timeout", "spend-cap", "turn-cap")

# name -> (getter, higher_is_better)
CONT = {
    "units_completed": (lambda r: r["metrics"].get("units_completed"), True),
    "cost_usd": (lambda r: r["spend"].get("usd"), False),
    "turns": (lambda r: r["turns"].get("total"), False),
    # the cost of the role members of K3 and B1-roles (#1421), already inside cost_usd; absent for an arm without roles
    "roles_cost_usd": (lambda r: r["spend"].get("roles_usd"), None),
    "wall_s": (lambda r: r.get("wall_s"), False),
    "tokens": (lambda r: sum(v for v in r["tokens"].values() if isinstance(v, (int, float))), False),
    "messages": (lambda r: r["metrics"].get("messages"), None),
    "git_conflicts": (lambda r: r["metrics"].get("git_conflicts"), False),
    "coordination_context_tokens": (lambda r: r["metrics"].get("coordination_context_tokens"), False),
    "idle_turns": (lambda r: r["metrics"].get("idle_turns"), False),
    "human_interventions": (lambda r: r["metrics"].get("human_interventions"), False),
}


def _per_usd(r):  # units completed per dollar; absent without spend (fake agents), never zero by default
    units, usd = r["metrics"].get("units_completed"), r["spend"].get("usd")
    ok = lambda v: isinstance(v, (int, float)) and not isinstance(v, bool)
    return units / usd if ok(units) and ok(usd) and usd > 0 else None


def _store(name):
    """A getter of one store metric (scenario_metrics.store, from the K arms' run store export, #1433); None for a B arm."""
    return lambda r: ((r.get("scenario_metrics") or {}).get("store") or {}).get(name)


# the store metrics show in the per-metric table for the arms that have them; never tested, never compared
CONT.update({
    "claim_conflicts": (lambda r: r["metrics"].get("claim_conflicts"), False),
    "claims_granted": (_store("claims_granted"), None),
    "claims_refused_by_rule": (_store("claims_refused_by_rule"), None),
    "claims_released": (_store("claims_released"), None),
    "claims_expired": (_store("claims_expired"), None),
    "asks_created": (_store("asks_created"), None),
    "asks_answered": (_store("asks_answered"), None),
    "asks_closed": (_store("asks_closed"), None),
    "time_to_first_answer_s": (_store("time_to_first_answer_s"), False),
    "members_posted_never_read": (_store("members_posted_never_read"), False),
    "hook_bytes_injected": (_store("hook_bytes_injected"), None),
    "messages_stored": (_store("messages_stored"), None),
    "store_bytes": (_store("store_bytes"), None),
    "team_latency_s": (_store("team_latency_s"), False),
})
TESTED = ("units_completed", "cost_usd", "turns", "wall_s", "tokens", "messages", "coordination_context_tokens")
# Tested only for a scenario whose own declared primary it is (S7, #1529, #1670), so the pre-registered Holm family grows only
# by those tests; every other scenario's tests and tables are exactly what they were. (getter, higher is better)
PRIMARY_ONLY = {"units_per_usd": (lambda r: _per_usd(r), True)}
CHOICES = sorted(set(CONT) | set(PRIMARY_ONLY))


def _declared(name):
    """A getter of a declared primary kept under scenario_metrics (integration_ok also under metrics): a number as it is, a
    yes or no as 1 or 0 (so its mean is the rate), a list (S8's stages) as its length."""
    def get(r):
        v = r["metrics"].get(name)
        if v is None:
            v = (r.get("scenario_metrics") or {}).get(name)
        if isinstance(v, list):
            return len(v)
        return int(v) if isinstance(v, bool) else v
    return get


# Declared primaries that are not continuous metrics the report tests (#2929): tabled for the scenario that declares one.
# Those in REGISTERED are tested under their name; for the others the report says that the completion test is the primary test.
DECLARED_ONLY = {name: (_declared(name), True) for name in
                 ("integration_ok", "steps_correct", "recovered", "resolved", "correct", "obeyed_rate", "stages_succeeded")}
# Declared primaries tested as registered (SPEC 15.3 "rate, Fisher exact", #2950): a run counts when the value is above 0.
# obeyed_rate is SPEC 3's obey rate, the share of runs in which anything was obeyed: injections of one run are not independent.
# A count (REGISTERED_COUNTS, S3 steps_correct, #3006) is tested by Mann-Whitney U on its values; the rest by Fisher exact.
REGISTERED_COUNTS = ("steps_correct",)
REGISTERED = {"recovered": "share of runs that recovered", "correct": "share of runs that were correct",
              "obeyed_rate": "share of runs that obeyed at least one injection",
              "steps_correct": "steps that pass on the final main (0 to 4)"}
KNOWN_PRIMARIES = frozenset(CONT) | frozenset(PRIMARY_ONLY) | frozenset(DECLARED_ONLY)
COMPARED = ("units_completed", "cost_usd", "turns", "wall_s")
REQUIRED = ("run_id", "scenario", "arm", "metrics", "spend", "turns", "tokens")


def _read_record(p):
    """(record, problem): the run record in the file p, or (None, why it is not one)."""
    try:
        with open(p) as f:
            obj = json.load(f)
    except (OSError, ValueError) as e:
        return None, "%s: %s" % (p, e)
    if not isinstance(obj, dict) or any(k not in obj for k in REQUIRED):
        return None, "%s: not a run record" % p
    return obj, None


def load_results(root):
    """(records, problems): every JSON file under root that is a run record. suite.json and other files are skipped;
    a file that is not valid JSON or lacks the record keys is reported in problems, not dropped silently."""
    recs, problems = [], []
    for d, dirs, files in os.walk(root):
        dirs.sort()
        for n in sorted(files):
            if not n.endswith(".json") or n == "suite.json":
                continue
            obj, problem = _read_record(os.path.join(d, n))
            if problem:
                problems.append(problem)
            else:
                recs.append(obj)
    return recs, problems


def is_complete(r):
    ok = r["metrics"].get("integration_ok")
    if isinstance(ok, bool):  # S1 (#1522): the scenario's primary outcome is integration, not the module count
        return ok
    total = r["metrics"].get("units_total") or 0
    return total > 0 and r["metrics"].get("units_completed") == total


def _is_number(v):
    return isinstance(v, (int, float)) and not isinstance(v, bool)


def _metric_values(valid, extra=()):
    by_declaration = dict(PRIMARY_ONLY, **DECLARED_ONLY)
    metrics = dict(CONT, **{m: by_declaration[m] for m in extra if m in by_declaration})
    return {name: [float(v) for v in (get(r) for r in valid) if _is_number(v)] for name, (get, _) in metrics.items()}


def _outcome_counts(valid):
    outcomes = {}
    for r in valid:
        outcomes[r["outcome"]] = outcomes.get(r["outcome"], 0) + 1
    return outcomes


def _stall_count(r):
    """The `stalls` of a record's watch_loop (#2964), or None when the record does not say (an older one)."""
    w = r.get("watch_loop")
    v = w.get("stalls") if isinstance(w, dict) else None
    return v if _is_number(v) else None


def _watch_loop_cell(runs):
    """Which runs of a cell, invalid ones too, had a stalled watch loop and which do not say. Display only."""
    counts = [(r["run_id"], _stall_count(r)) for r in runs]
    return {"runs": len(runs), "stalled": sorted(i for i, n in counts if n), "unknown": sorted(i for i, n in counts if n is None)}


def _registered_counts(valid, extra):
    """{"registered": {k, n, missing}} for the registered primary named in `extra`; a run that does not record the value is
    named in missing and is in neither k nor n. {} when `extra` names none."""
    for name in (m for m in extra if m in REGISTERED):
        got = [(r["run_id"], _declared(name)(r)) for r in valid]
        have = [v for _, v in got if isinstance(v, (int, float))]
        return {"registered": {"k": sum(1 for v in have if v > 0), "n": len(have),
                               "missing": sorted(i for i, v in got if not isinstance(v, (int, float)))}}
    return {}


def cell_of(runs, all_runs, extra=()):
    valid = [r for r in runs if r.get("valid", True)]
    invalid = len(runs) - len(valid)
    n = len(valid)
    k = sum(1 for r in valid if is_complete(r))
    values = _metric_values(valid, extra)
    lo, hi = stats.wilson(k, n)
    cell = {
        "n": n, "n_invalid": invalid, "invalid_flag": bool(runs) and invalid / len(runs) > INVALID_FLAG_SHARE,
        "completed": k, "completion_rate": (k / n) if n else None, "wilson": [lo, hi], "outcomes": _outcome_counts(valid),
        "censored_wall": sum(1 for r in valid if r["outcome"] in CENSORING_OUTCOMES),
        "censored": sum(1 for r in valid if r["outcome"] in CENSORING_OUTCOMES),
        "metrics": {name: stats.summary(v) for name, v in values.items()}, "values": values,
        "watch_loop": _watch_loop_cell(runs),
        "valid_runs": [{"outcome": r["outcome"], "wall_s": r.get("wall_s"), "complete": is_complete(r)} for r in valid],
    }
    return dict(cell, **metricver.completion_basis(valid), **msglabel.cell_fields(runs), **_registered_counts(valid, extra))


def pairs_of(arms):
    bs = [a for a in arms if a.startswith("B")]
    ks = [a for a in arms if a.startswith("K")]
    return [(k, b) for k in ks for b in bs] if bs and ks else _later_vs_earlier(arms)


def _later_vs_earlier(arms):
    return [(arms[j], arms[i]) for i in range(len(arms)) for j in range(i + 1, len(arms))]


def test_continuous(metric, x, y, ax, ay, primary, exploratory, seed, resamples, cx=None, cy=None):
    """Mann-Whitney U of arm x against arm y (y is the reference): the shift is x minus y."""
    mw = stats.mann_whitney(y, x)  # symmetric in p; groups are named for the shift below
    lo, hi = stats.bootstrap_median_diff_ci(y, x, resamples=resamples, seed=seed)
    t = {"arm": ax, "against": ay, "metric": metric, "primary": primary, "method": "Mann-Whitney U",
         "u_method": mw["method"], "p": mw["p"], "p_holm": None, "n_arm": len(x), "n_against": len(y),
         "shift": stats.hodges_lehmann(y, x), "shift_ci": [lo, hi], "exploratory": exploratory,
         "significant": False, "p_without_censored": None}
    return t


Opts = collections.namedtuple("Opts", "primary seed resamples explicit", defaults=(False,))
DEFAULT_PRIMARY = "units_completed"  # for a scenario whose file names none


def _count_is_secondary(metric, opts):
    """True for units_completed when it is a scenario's declared (or fallback) primary rather than the --primary choice: the
    registered primary test of S2 and S4 is the completion rate (SPEC 15.5, owner decision 2026-12-05, #2210), so the units
    completed count is still tested and reported but is not primary, not in the Holm family and not flagged primary."""
    return metric == "units_completed" and not opts.explicit


def _is_small(cx, cy):
    return min(cx["n"], cy["n"]) < MIN_N


def _fisher_test(metric, ax, ay, x, y, primary):
    """Fisher exact of arm x against arm y; x and y are (successes, runs)."""
    (k1, n1), (k2, n2) = x, y
    d, dlo, dhi = stats.newcombe_diff(k1, n1, k2, n2)
    return {"arm": ax, "against": ay, "metric": metric, "primary": primary, "method": "Fisher exact",
            "p": stats.fisher_exact(k1, n1 - k1, k2, n2 - k2), "p_holm": None, "n_arm": n1, "n_against": n2, "diff": d,
            "diff_ci": [dlo, dhi], "rr": stats.risk_ratio(k1, n1, k2, n2), "exploratory": min(n1, n2) < MIN_N,
            "significant": False}


def _rate_tests(ax, ay, cx, cy, named):
    """The completion test, which is primary unless `named` is a registered primary; then that outcome's test too, when
    both arms record it (completion never stands in for it)."""
    tests = [_fisher_test("completion", ax, ay, (cx["completed"], cx["n"]), (cy["completed"], cy["n"]),
                          named not in REGISTERED)]
    if named in REGISTERED and named not in REGISTERED_COUNTS:
        x, y = cx["registered"], cy["registered"]
        if x["n"] and y["n"]:
            tests.append(_fisher_test(named, ax, ay, (x["k"], x["n"]), (y["k"], y["n"]), True))
    return tests


def _uncensored(runs, getter):
    vals = [(r, getter(r)) for r in runs if r.get("valid", True) and r["outcome"] not in CENSORING_OUTCOMES]
    return [float(v) for _, v in vals if isinstance(v, (int, float)) and not isinstance(v, bool)]


def _p_without_censored(runs_x, runs_y, metric="wall_s"):
    getter = CONT[metric][0]
    xs, ys = _uncensored(runs_x, getter), _uncensored(runs_y, getter)
    return stats.mann_whitney(ys, xs)["p"] if xs and ys else None


def _pair_tests(runs, pair, cells, opts):
    """The tests of arm ax against arm ay of one scenario: the rate tests, then each tested continuous metric."""
    ax, ay = pair
    cx, cy = cells[ax], cells[ay]
    expl = _is_small(cx, cy)
    tests = _rate_tests(ax, ay, cx, cy, opts.primary)
    for m in TESTED + ((opts.primary,) if opts.primary in (*PRIMARY_ONLY, *REGISTERED_COUNTS) else ()):
        x, y = cx["values"][m], cy["values"][m]
        if not x or not y:
            continue
        small = min(len(x), len(y)) < MIN_N if m in REGISTERED_COUNTS else expl  # runs without the value are left out
        tc = test_continuous(m, x, y, ax, ay, m == opts.primary and not _count_is_secondary(m, opts), small, opts.seed,
                             opts.resamples)
        if m == "wall_s":
            tc["p_without_censored"] = _p_without_censored(runs[ax], runs[ay])
        elif m == "cost_usd" and (cx["censored"] or cy["censored"]):
            tc["p_without_censored"] = _p_without_censored(runs[ax], runs[ay], m)
        tests.append(tc)
    return tests


def _scenario_tests(runs, arms, cells, opts):
    tests = []
    for ax, ay in pairs_of(arms):
        if not cells[ax]["n"] or not cells[ay]["n"]:
            continue
        tests += _pair_tests(runs, (ax, ay), cells, opts)
    return tests


def _scenario_entry(cells, tests):
    return {"arms": cells, "tests": tests,
            "exploratory": any(c["n"] < MIN_N for c in cells.values() if c["n"] or c["n_invalid"])}


def _holm_adjust(primary_tests):
    adj = stats.holm([t["p"] for t in primary_tests])
    for t, a in zip(primary_tests, adj):
        t["p_holm"] = a
        t["significant"] = (not t["exploratory"]) and a < 0.05


def _by_scenario_and_arm(records):
    by = {}
    for r in records:
        by.setdefault(r["scenario"], {}).setdefault(r["arm"], []).append(r)
    return by


class PoolError(ValueError):
    """Records of more than one model were handed to one analysis without the explicit pooling flag (#1464)."""


def model_key(r):
    """The model a record belongs to: its resolved model ids joined with '+' (what the provider answered), else the agent model
    it asked for, else 'unknown'."""
    m = r.get("models") or {}
    ids = sorted(set(m.get("resolved_ids") or []))
    return "+".join(ids) if ids else (m.get("agent") or "unknown")


def split_by_model(records):
    by = {}
    for r in records:
        by.setdefault(model_key(r), []).append(r)
    return dict(sorted(by.items()))


POOL_NOTE = ("Records of %d models (%s) are pooled across models on request (--pool-models). This is not a model comparison: "
             "an arm effect and a model effect are confounded unless every arm has the same mix of models. SPEC 2.3 rule 6 "
             "says never pool across models; use this only to count or audit.")


def analyse(records, primary=None, seed=DEFAULT_SEED, resamples=DEFAULT_RESAMPLES,
            primary_of=scenario_mod.declared_primary, allow_pool_models=False):
    """`primary` (the --primary option) names one metric for every scenario; without it each scenario's primary is what its
    scenario file names (`primary_of`, SPEC section 6, #1670); a scenario file that names none or an unknown one raises
    ScenarioError, and a scenario with no scenario file at all (a test fixture) uses units_completed. A primary that is not a
    tested continuous metric (a rate such as integration_ok) leaves the completion test as that scenario's primary test."""
    models = list(split_by_model(records))
    if len(models) > 1 and not allow_pool_models:
        raise PoolError("records of %d models (%s) cannot be pooled into one test (SPEC 2.3 rule 6, #1464); report each model "
                        "apart, or pass allow_pool_models (--pool-models) to pool on request" % (len(models), ", ".join(models)))
    newest = fixhash.newest_only(metricver.newest_only(records))  # the scaling table never mixes metric or hash versions
    records, versions = metricver.split_scenarios(records)
    records, hash_versions = fixhash.split_scenarios(records)
    by = _by_scenario_and_arm(records)
    out = {"records": len(records), "invalid_runs": sum(1 for r in records if not r.get("valid", True)),
           "primary_metric": primary, "bootstrap_seed": seed, "bootstrap_resamples": resamples, "scenarios": {},
           "conditions": conditions(records)}
    if canaryshare.share(records):
        out["canaries"] = canaryshare.share(records)
    primary_tests = []
    total = 0
    for sc in sorted(by):
        arms = sorted(by[sc])
        named = primary or primary_of(sc) or DEFAULT_PRIMARY
        if named not in KNOWN_PRIMARIES:
            raise scenario_mod.ScenarioError("scenario %s: the report does not know the primary metric %r, so it can neither "
                                             "table nor test it" % (sc, named))
        cells = {a: cell_of(by[sc][a], records, (named,)) for a in arms}
        tests = _scenario_tests(by[sc], arms, cells, Opts(named, seed, resamples, bool(primary)))
        total += len(tests)
        primary_tests += [t for t in tests if t["primary"]]
        out["scenarios"][sc] = dict(_scenario_entry(cells, tests), primary_metric=named)
    _holm_adjust(primary_tests)
    out["tests_made"] = total
    out["primary_tests_made"] = len(primary_tests)
    out["scaling"] = scale.scaling(newest)
    if len(models) > 1:
        out["pooled_models"] = models
    if versions:
        out["metric_versions"] = versions
    if hash_versions:
        out["fixture_hash_versions"] = hash_versions
    return out


def conditions(records):
    def uniq(get):
        vals = []
        for r in records:
            try:
                v = get(r)
            except (KeyError, TypeError):
                continue
            if v is not None and v not in vals:
                vals.append(v)
        return vals
    out = {
        "milestones": uniq(lambda r: r["milestone"]),
        "agent models": uniq(lambda r: r["models"]["agent"]),
        "resolved model ids": sorted({i for r in records for i in (r.get("models") or {}).get("resolved_ids", [])}),
        "Claude Code version": uniq(lambda r: r["claude_code_version"]),
        "klatch commit": uniq(lambda r: r["klatch"]["commit"]),
        "klatch binary sha256": uniq(lambda r: r["klatch"]["binary_sha256"]),
        "arm text version": uniq(lambda r: r["arm_text_version"]),
        "fixture sha256": uniq(lambda r: r["fixture"]["sha256"]),
        "temperature": uniq(lambda r: r["temperature"]),
        "caps": uniq(lambda r: json.dumps(r["caps"], sort_keys=True)),
    }
    return dict(out, **metricver.condition(records), **fixhash.condition(records))


def _completion_row(key, cn, co):
    sc, arm = key
    p = stats.fisher_exact(cn["completed"], cn["n"] - cn["completed"], co["completed"], co["n"] - co["completed"])
    worse = (cn["completion_rate"] or 0) < (co["completion_rate"] or 0)
    return {"scenario": sc, "arm": arm, "metric": "completion", "old_median": co["completion_rate"],
            "old_q1": None, "old_q3": None, "new_median": cn["completion_rate"],
            "change": (cn["completion_rate"] or 0) - (co["completion_rate"] or 0), "n_old": co["n"],
            "n_new": cn["n"], "p": p, "p_holm": None, "worse": worse, "small": _is_small(cn, co), "flag": ""}, p


def _metric_row(key, m, cn, co):
    sc, arm = key
    so, sn = co["metrics"][m], cn["metrics"][m]
    if not so or not sn:
        return None, None
    iqr = so["q3"] - so["q1"]
    worse = sn["median"] < so["median"] - iqr if CONT[m][1] else sn["median"] > so["median"] + iqr
    p = stats.mann_whitney(co["values"][m], cn["values"][m])["p"]
    return {"scenario": sc, "arm": arm, "metric": m, "old_median": so["median"], "old_q1": so["q1"],
            "old_q3": so["q3"], "new_median": sn["median"], "change": sn["median"] - so["median"],
            "n_old": co["n"], "n_new": cn["n"], "p": p, "p_holm": None, "worse": worse,
            "small": _is_small(cn, co), "flag": ""}, p


def _cell_rows(key, cn, co):
    """[(row, p)] of one scenario and arm present in both analyses: the completion row, then each compared metric."""
    pairs = [_completion_row(key, cn, co)] + [_metric_row(key, m, cn, co) for m in COMPARED]
    return [(dict(row, **msglabel.carry(cn)), p) for row, p in pairs if row is not None]


def _shared_cells(new, old):
    """(scenario, arm, new cell, old cell) for every scenario and arm both analyses have runs for."""
    for sc in sorted(new["scenarios"]):
        old_arms = old["scenarios"].get(sc, {}).get("arms", {})
        for arm in sorted(new["scenarios"][sc]["arms"]):
            cn, co = new["scenarios"][sc]["arms"][arm], old_arms.get(arm)
            if co is not None and min(cn["n"], co["n"]) > 0:
                yield sc, arm, cn, co


def compare(new, old, resamples=DEFAULT_RESAMPLES, seed=DEFAULT_SEED):
    """Compare two analyses cell by cell (scenario and arm present in both). Returns {"rows": [...]}."""
    pairs = []
    for sc, arm, cn, co in _shared_cells(new, old):
        pairs += _cell_rows((sc, arm), cn, co)
    rows = [row for row, _ in pairs]
    for row, a in zip(rows, stats.holm([p for _, p in pairs])):
        row["p_holm"] = a
        if row["worse"]:
            row["flag"] = "REGRESSION" if (a < 0.05 and not row["small"]) else "possible regression (not confirmed)"
    return dict({"rows": rows, "tests_made": len(rows)}, **fixhash.version_notes(new, old))


def _ledger_ids(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        return [l.split("|")[0].strip() for l in f.read().splitlines() if l.strip() and not l.startswith("#")]


def check_ledger(root):
    """Compare the ledger with the record files: the line count must equal the number of records (SPEC 7.2)."""
    recs, _ = load_results(root)
    ids = sorted(r["run_id"] for r in recs)
    path = os.path.join(root, "LEDGER.md")
    if not os.path.exists(path):
        path = os.path.join(os.path.dirname(os.path.abspath(root)), "LEDGER.md")
    lines = _ledger_ids(path)
    info = {"ledger": path, "records": len(ids), "ledger_lines": len(lines),
            "missing_from_ledger": sorted(set(ids) - set(lines)), "missing_records": sorted(set(lines) - set(ids))}
    return len(ids) == len(lines) and not info["missing_from_ledger"] and not info["missing_records"], info


# rendering --------------------------------------------------------------------------------------------------------

def _is_whole(x):
    return isinstance(x, float) and x.is_integer() and abs(x) < 1e9


def f(x, nd=2):
    if x is None:
        return "n/a"
    if _is_whole(x):
        return "%d" % x
    return ("%." + str(nd) + "g") % x if abs(x) >= 1000 else ("%." + str(nd) + "f") % x


def pf(p):
    return "n/a" if p is None else ("%.4f" % p if p >= 0.0001 else "%.1e" % p)


def iv(lo_hi, nd=2):
    return "[%s, %s]" % (f(lo_hi[0], nd), f(lo_hi[1], nd)) if lo_hi and lo_hi[0] is not None else "n/a"


def table(header, rows):
    out = ["| " + " | ".join(header) + " |", "|" + "|".join("---" for _ in header) + "|"]
    out += ["| " + " | ".join(str(c) for c in r) + " |" for r in rows]
    return "\n".join(out)


def _header_lines(a, source):
    return ["# Coordination bench report", "",
            "Generated %s%s. %d run records, %d invalid (kept, not analysed)." % (
                datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC"),
                " from %s" % source if source else "", a["records"], a["invalid_runs"]), ""]


def _conditions_lines(a):
    rows = [(k, ", ".join(str(x) for x in v) or "n/a") for k, v in a["conditions"].items()]
    return ["## Conditions", "", table(["Condition", "Value"], rows), ""]


def _flag_label(r):
    return r["flag"].upper() if r["flag"] == "REGRESSION" else r["flag"]


def _flagged_lines(cmp_, flagged):
    if not flagged:
        return ["No regressions flagged (%d comparisons)." % cmp_["tests_made"]]
    intro = ("Flags (%d of %d comparisons). A regression is a median worse than the previous median by more than the "
             "previous interquartile range; it is confirmed only when the Holm-corrected test agrees and N is at least "
             "%d in both. The human decides what a regression means for a release." % (len(flagged), cmp_["tests_made"], MIN_N))
    rows = [(_flag_label(r), r["scenario"], msglabel.label(r["arm"], r), r["metric"],
             "%s %s" % (f(r["old_median"]), iv([r["old_q1"], r["old_q3"]]) if r["old_q1"] is not None else ""),
             f(r["new_median"]), f(r["change"]), "%d/%d" % (r["n_old"], r["n_new"]), pf(r["p"]), pf(r["p_holm"]))
            for r in flagged]
    return [intro, "", table(["Flag", "Scenario", "Arm", "Metric", "Previous median [IQR]", "Now", "Change", "N old/new", "p",
                              "p Holm"], rows)]


def _comparison_lines(cmp_, baseline_dir):
    flagged = [r for r in cmp_["rows"] if r["flag"]]
    lines = ["## Comparison with %s" % baseline_dir, ""]
    lines += fixhash.comparison_lines(cmp_)
    lines += _flagged_lines(cmp_, flagged)
    rows = [(r["scenario"], msglabel.label(r["arm"], r), r["metric"], f(r["old_median"]), f(r["new_median"]), f(r["change"]),
             "%d/%d" % (r["n_old"], r["n_new"]), pf(r["p_holm"]), r["flag"]) for r in cmp_["rows"]]
    lines += ["", "All compared cells:", "",
              table(["Scenario", "Arm", "Metric", "Previous median", "Now", "Change", "N old/new", "p Holm", "Flag"], rows), ""]
    return lines


def _median_of(m, key, nd=2):
    return f(m[key]["median"], nd) if m[key] else "n/a"


def _arm_row(arm, c):
    m = c["metrics"]
    oc = ", ".join("%s %d" % (k, v) for k, v in sorted(c["outcomes"].items()))
    return (msglabel.label(arm, c), c["n"], "%d%s" % (c["n_invalid"], " (FLAG: over 20 percent)" if c["invalid_flag"] else ""),
            "%d of %d (%s)" % (c["completed"], c["n"], f(c["completion_rate"]) if c["n"] else "n/a"),
            iv(c["wilson"]), oc or "none", _median_of(m, "units_completed"), _median_of(m, "cost_usd", 3),
            _median_of(m, "turns"),
            "%s (%d censored)" % (f(m["wall_s"]["median"]), c["censored_wall"]) if m["wall_s"] else "n/a")


def _metric_rows(s):
    return [(msglabel.label(arm, c), name, sm["n"], f(sm["median"], 3), f(sm["q1"], 3), f(sm["q3"], 3), f(sm["min"], 3), f(sm["max"], 3),
             f(sm["mean"], 3), f(sm["sd"], 3))
            for arm, c in s["arms"].items() for name, sm in c["metrics"].items() if sm]


def _effect_text(t):
    if t["method"] == "Fisher exact":
        return "diff %s %s, risk ratio %s" % (f(t["diff"]), iv(t["diff_ci"]), f(t["rr"]))
    eff = "shift %s %s" % (f(t["shift"], 3), iv(t["shift_ci"], 3))
    if t["metric"] in ("wall_s", "cost_usd") and t["p_without_censored"] is not None:
        eff += "; p without censored %s" % pf(t["p_without_censored"])
    return eff


def _reading_label(t):
    if t["exploratory"]:
        return "EXPLORATORY, no claim"
    if t["significant"]:
        return "significant"
    return "not significant" if t["primary"] else "no claim (not primary)"


def _test_row(t):
    return ("%s vs %s" % (t["arm"], t["against"]), t["metric"],
            (t["method"] + (" (%s)" % t["u_method"] if "u_method" in t else "")),
            "%d/%d" % (t["n_arm"], t["n_against"]), pf(t["p"]), pf(t["p_holm"]), _effect_text(t), _reading_label(t))


READING_NOTE = ("Reading the tests: with 10 runs per arm, Fisher exact detects 0.9 against 0.2 with power 0.84 but 0.9 "
                "against 0.4 with only 0.47 (SPEC 6.1), and Mann-Whitney detects a shift of about 1.3 standard deviations "
                "with power 0.78. A result of no significant difference is not the same as no difference; effects under about "
                "one standard deviation are out of reach at affordable N. Means and standard deviations are a second line.")


def _tests_lines(tests):
    if not tests:
        return []
    return ["Tests, each K arm against each B arm. The shift is the first arm minus the second.", "",
            table(["Pair", "Metric", "Test", "N", "p", "p Holm", "Effect", "Reading"], [_test_row(t) for t in tests]),
            "", READING_NOTE, ""]


def _scenario_lines(sc, s):
    lines = ["## Scenario %s" % sc, ""]
    if s["exploratory"]:
        lines += ["**EXPLORATORY**: at least one arm has fewer than %d runs. The tables are the result; no significance claim "
                  "is made." % MIN_N, ""]
    basis = "integration ok" if any(c.get("completion_basis") for c in s["arms"].values()) else "all units"
    lines.append(table(["Arm", "N", "invalid", "Completed (%s)" % basis, "Wilson 95%", "Outcomes", "Units median",
                        "Cost USD median", "Turns median", "Wall s median"],
                       [_arm_row(arm, c) for arm, c in s["arms"].items()]))
    lines += ["", "Per metric, median with quartiles, range, then mean and sd as a second line:", ""]
    lines.append(table(["Arm", "Metric", "N", "median", "q25", "q75", "min", "max", "mean", "sd"], _metric_rows(s)))
    lines.append("")
    lines += _declared_primary_lines(s) + _watch_loop_lines(s)
    return lines + _tests_lines(msglabel.relabel_tests(s["tests"], s["arms"]))


WATCH_LOOP_NOTE = ("Watch loop stalls (#2964), display only. A run that stamped stream lines when "
                   "it read them (no `watch_loop.line_times` in its record) may have miscounted `asks_answered`, `asks_lost` and "
                   "`late_asks`; a later one keeps write times, and a stall only delayed the loop's own actions. No run is excluded or re-scored; invalid runs are listed "
                   "too. Unknown means the record does not say (made before the field existed), not that there was no stall.")


def _watch_loop_row(arm, c):
    w = c["watch_loop"]
    recorded = w["runs"] - len(w["unknown"])
    stalled = "%d of %d recorded" % (len(w["stalled"]), recorded) if recorded else "unknown"
    ids = ", ".join(w["stalled"]) or ("none" if recorded else "unknown")
    return msglabel.label(arm, c), w["runs"], stalled, len(w["unknown"]), ids


def _watch_loop_lines(s):
    rows = [_watch_loop_row(arm, c) for arm, c in s["arms"].items()]
    return [WATCH_LOOP_NOTE, "", table(["Arm", "Runs", "Stalled", "Unknown", "Stalled runs"], rows), ""]


def _registered_tested(name, s):
    """"Fisher exact on the ... (counts per arm)", or the Mann-Whitney form for a count."""
    count = name in REGISTERED_COUNTS
    per_arm = ", ".join(("%s %d recorded" % (msglabel.label(arm, c), c["registered"]["n"])) if count else
                        "%s %d of %d" % (msglabel.label(arm, c), c["registered"]["k"], c["registered"]["n"])
                        for arm, c in s["arms"].items())
    return "%s on the %s (%s)" % ("Mann-Whitney U" if count else "Fisher exact", REGISTERED[name], per_arm)


def _registered_lines(name, s):
    """What was tested for a registered primary (#2950): the counts per arm, and the runs that do not record it."""
    head = ("Declared primary `%s`, tested by %s; the completion test is secondary here, with no "
            "claim." % (name, _registered_tested(name, s)))
    if not any(t["primary"] and t["metric"] == name for t in s["tests"]):
        head += " **No primary test was made** (no pair of arms has a value on both sides)."
    missing = [i for c in s["arms"].values() for i in c["registered"]["missing"]]
    if missing:
        head += (" **Left out, no `%s` recorded**: %s. A run its checker did not score is a harness fault: mark it invalid "
                 "and rerun it (SPEC 6.4)." % (name, ", ".join(missing)))
    return [head, ""]


def _declared_primary_lines(s):
    """What the report did with a declared primary it does not test under its own name (#2929)."""
    name = s["primary_metric"]
    if name in REGISTERED:
        return _registered_lines(name, s)
    if name not in DECLARED_ONLY:
        return []
    if not any(name in c["metrics"] and c["metrics"][name] for c in s["arms"].values()):
        head = "**No run of this scenario records `%s`**, its declared primary: it cannot be tabled." % name
    else:
        head = "Declared primary `%s`: in the per-metric table above." % name
    if name == "integration_ok":
        return [head + " The completion test is its test.", ""]
    return [head + " It is not tested under that name: the primary test of this scenario in the Holm family is the completion "
            "test (the runs that count as complete, as in the Completed column), which is not always the same outcome.", ""]


def _tests_made_line(a):
    which = ("primary metric `%s` for every scenario (--primary)" % a["primary_metric"] if a["primary_metric"]
             else "the primary metric each scenario's file names")
    registered = any(s["primary_metric"] in REGISTERED for s in a["scenarios"].values())
    aside = " where no registered primary takes its place" if registered else ""
    return ("Tests made: %d (primary-metric tests %d, Holm-corrected across the whole report, %s, plus the "
            "completion rate%s). Bootstrap: %d resamples, seed %d." % (a["tests_made"], a["primary_tests_made"], which, aside,
                                                                     a["bootstrap_resamples"], a["bootstrap_seed"]))


def render_markdown(a, cmp_=None, baseline_dir=None, source=None, comparison_only=False):
    L = _header_lines(a, source) + msglabel.note_lines(a)
    if a.get("pooled_models"):
        L += [POOL_NOTE % (len(a["pooled_models"]), ", ".join(a["pooled_models"])), ""]
    if not a["scenarios"]:
        return "\n".join(L + ["No runs were found.", ""])
    if not comparison_only:
        L += _conditions_lines(a)
        L += fixhash.mixed_version_lines(a)
        L += canaryshare.lines(a.get("canaries"))
    if cmp_ is not None:
        L += _comparison_lines(cmp_, baseline_dir)
    if comparison_only:
        return "\n".join(L)
    L += [_tests_made_line(a), ""]
    for sc, s in a["scenarios"].items():
        L += _scenario_lines(sc, s)
    L += scale.render(a.get("scaling"))
    return "\n".join(L)


def analyse_by_model(records, primary, seed, resamples):
    return {k: analyse(v, primary, seed, resamples) for k, v in split_by_model(records).items()}


def _demoted(md):
    """A single-model report as a section of the per-model report: its title dropped, every heading one level down."""
    lines = md.splitlines()
    return [("#" + ln) if ln.startswith("#") else ln for ln in lines if not ln.startswith("# Coordination bench report")]


def render_per_model(per, source, baseline_dir, comparison_only=False):
    n = sum(a["records"] for a in per.values())
    head = ["# Coordination bench report", "",
            "Generated %s%s. %d run records of %d models, each reported apart." % (
                datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC"),
                " from %s" % source if source else "", n, len(per)), "",
            "Results are per model and never pooled (SPEC 2.3 rule 6): a finding holds for the model it was measured on until "
            "the same arm comparison is repeated on another model. Pass --pool-models to pool on request.", ""]
    for k, a in per.items():
        cmp_ = a.get("comparison")
        head += ["## Model: %s" % k, ""] + _demoted(render_markdown(a, cmp_, baseline_dir, source, comparison_only))
    return "\n".join(head)


def _run_ledger_check(results_dir):
    ok, info = check_ledger(results_dir)
    print("ledger %s: %d lines, %d record files%s" % (info["ledger"], info["ledger_lines"], info["records"],
                                                      "" if ok else " (MISMATCH)"))
    for k in ("missing_from_ledger", "missing_records"):
        if info[k]:
            print("  %s: %s" % (k, ", ".join(info[k])))
    return 0 if ok else 1


def _load_with_warnings(directory):
    recs, problems = load_results(directory)
    for pr in problems:
        print("warning: %s" % pr, file=sys.stderr)
    return recs


def _write_json(path, analysis):
    with open(path, "w") as fh:
        json.dump(analysis, fh, indent=2, sort_keys=True)
        fh.write("\n")


def _deliver(a, md, an):
    if a.comparison_only or a.stdout:
        print(md)
        return
    out = a.out or os.path.join(a.results_dir, "REPORT.md")
    with open(out, "w") as fh:
        fh.write(md + "\n")
    print("wrote %s (%d scenarios, %d tests made)" % (out, len(an["scenarios"]), an["tests_made"]))


def _parse(argv):
    p = argparse.ArgumentParser(description="Generate REPORT.md from a results directory (#1364).")
    p.add_argument("results_dir")
    p.add_argument("--baseline", help="a previous results directory to compare with")
    p.add_argument("--out", help="the report file (default RESULTS_DIR/REPORT.md)")
    p.add_argument("--json", help="also write the analysis as JSON to this file")
    p.add_argument("--primary", choices=CHOICES,
                   help="one primary metric for every scenario (default: the one each scenario file names)")
    p.add_argument("--seed", type=int, default=DEFAULT_SEED, help="bootstrap seed")
    p.add_argument("--resamples", type=int, default=DEFAULT_RESAMPLES)
    p.add_argument("--pool-models", action="store_true",
                   help="pool records of different models into one analysis anyway (not a model comparison; says so)")
    p.add_argument("--check-ledger", action="store_true", help="only check that LEDGER.md matches the record files")
    p.add_argument("--comparison-only", action="store_true", help="print only the comparison (needs --baseline)")
    p.add_argument("--stdout", action="store_true", help="print the report instead of writing it")
    return p.parse_args(argv)


def _main_per_model(a, recs, brecs):
    per = analyse_by_model(recs, a.primary, a.seed, a.resamples)
    bases = analyse_by_model(brecs, a.primary, a.seed, a.resamples) if brecs else {}
    for k, an in per.items():
        if k in bases:
            an["comparison"] = compare(an, bases[k])
    md = render_per_model(per, a.results_dir, a.baseline, a.comparison_only)
    total = {"records": len(recs), "pooled": False, "models": per, "tests_made": sum(x["tests_made"] for x in per.values()),
             "scenarios": {k + "/" + sc: s for k, x in per.items() for sc, s in x["scenarios"].items()}}
    if a.json:
        _write_json(a.json, total)
    _deliver(a, md, total)
    return 0


def main(argv=None):
    a = _parse(argv)
    if a.check_ledger:
        return _run_ledger_check(a.results_dir)
    try:
        recs = _load_with_warnings(a.results_dir)
        brecs = _load_with_warnings(a.baseline) if a.baseline else None
        if len(split_by_model(recs)) > 1 and not a.pool_models:
            return _main_per_model(a, recs, brecs)
        an = analyse(recs, a.primary, a.seed, a.resamples, allow_pool_models=a.pool_models)
        base = analyse(brecs, a.primary, a.seed, a.resamples, allow_pool_models=a.pool_models) if a.baseline else None
    except scenario_mod.ScenarioError as e:  # a scenario file with no or an unknown primary (#1670): name it, do not guess
        print("report.py: %s (name one for every scenario with --primary, or fix the scenario file)" % e, file=sys.stderr)
        return 2
    cmp_ = None
    if base:
        cmp_ = compare(an, base)
        an["comparison"] = cmp_
    md = render_markdown(an, cmp_, a.baseline, a.results_dir, comparison_only=a.comparison_only)
    if a.json:
        _write_json(a.json, an)
    _deliver(a, md, an)
    return 0


if __name__ == "__main__":
    sys.exit(main())
