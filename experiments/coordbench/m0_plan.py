#!/usr/bin/env python3
"""The M0 runbook (#1380): the exact commands, in order, of the paid M0 run, with their cost, and the approval file to fill in.

    python3 experiments/coordbench/m0_plan.py                          print the runbook
    python3 experiments/coordbench/m0_plan.py --approval-template FILE write the approval file template (refuses to overwrite)

Nothing is executed: this file starts no process, opens no network connection and never reads a credential. It reads the scenario
files, the cost model (`m0_cost.py`, `cost_model.json`) and the fixtures, and prints. A person runs the printed commands, after
the owner has chosen the budget (SPEC section 15.9), signed the pre-registration (`preregister.py sign`) and written the approval
file (section 8). The commands use shell variables for the machine-specific paths and the approval file, so the text holds no
secret and no invented budget. Standard library only."""
import argparse
import json
import math
import os
import shlex
import sys

import approval
import m0_cost
import runcli

HERE = os.path.dirname(os.path.abspath(__file__))
SUITE_ID = "m0"
SEED = 1000  # owner decision 2026-12-04, SPEC 15.4
MODEL = "claude-haiku-5-5"  # SPEC 15.4; Anthropic publishes no dated id for it
ARM_TEXT_VERSION = "proposed-2"  # a label for people (SPEC 7.1); the id the pilot of arms/PILOT.md used
RUN = "python3 experiments/coordbench/run.py"
# The M0 set in the order of SPEC 15.3: scenario, then the variants that run (None: the fixture as it is). S2 is T-shared
# (the primary topology); S6 is its two variants, each its own cell; S10 is part 1.
SCENARIOS = (("S1", (None,)), ("S2", ("shared",)), ("S3", (None,)), ("S4", (None,)), ("S6", ("claim", "ask")), ("S10", (None,)))
BASELINES, KLATCH_ARMS = ("B0", "B1"), ("K1", "K2")
QUESTIONS = (
    "TO DECIDE (owner), SPEC 15.9: the budget figure and the caps it implies. SPEC section 15 is the M0 scope (owner decision "
    "2026-12-05; SPEC 8.1 is superseded for M0, S5 is not in M0). The cost table (m0_cost.py, computed when this text is printed) "
    "gives {runs} runs, central {central:.2f} USD, band {low:.2f} to {high:.2f} USD on Haiku 5.5 ({central_s6_once:.2f} USD central if "
    "S6 ran one variant only).",
    "Decided 2026-12-05 (#1380): in 15.6 a rate's 'one whole unit' is 1/N of a rate (0.10 at N = 10, 0.05 at N = 20), and S6 is "
    "N = 10 per arm per variant, 60 runs (SPEC 15.4 and the historical 8.1 table both count 60).",
    "Run B1 once first (the #1365 pilot)? B1 has never run: S1 B1 is derived from the other three arms and every other B1 cell is "
    "a planning figure (%d of the 20 cells have no real run).",
    "TO DECIDE (owner), after the pilot: the cap over the whole M0 (`plan_budget_usd` in the approval file, `--max-plan-usd` on "
    "every command). Each run.py call still enforces its own suite cap and starts its own count at 0, so the %d commands below "
    "are bound together only by the plan spend file; a number is not proposed here.",
)


def budget_question_figures():
    """The figures of question 1, all from `m0_cost` (the central and band of SPEC section 15's 290 runs); none is typed here."""
    t = m0_cost.totals()
    s6 = [r for r in m0_cost.rows() if r["scenario"] == "S6"][0]["central"]
    return {"runs": t["runs"], "central": t["central"], "low": t["low"], "high": t["high"],
            "central_s6_once": t["central"] - s6 / 2}


def _scenario(scn):
    with open(os.path.join(HERE, "scenarios", scn.lower() + ".json"), encoding="utf-8") as f:
        return json.load(f)


def quote(token):
    """A shell word: a shell variable stays a variable (in double quotes), everything else is quoted as needed."""
    return '"%s"' % token if token.startswith("$") else shlex.quote(token)


def _planning_usd(scn):
    return m0_cost._planning()[scn.lower()]


def _command(scn, variant):
    spec = _scenario(scn)
    arms = tuple(spec.get("arms_at_m0") or spec["arms"])
    n = spec["n_per_arm"]["m0"]
    caps = spec["caps"]
    cells = [r for r in m0_cost.rows() if r["scenario"] == scn][0]["cells"]
    cells = [next(c for c in cells if c["arm"] == a) for a in arms]
    cm = runcli.load_cost_model()
    runs = n * len(arms)
    argv = ["--fixture", spec["fixture"]] + (["--variant", variant] if variant else [])
    ratio = m0_cost.cost_ratio("haiku")  # the scenario files' caps and the planning figures are Haiku 4.5 figures
    run_cap = math.ceil(round(caps["per_run_usd"] * ratio * 100, 6)) / 100
    suite_cap = _planning_usd(scn) * ratio * runs * cm["suite_cap_factor"]
    argv += ["--arm", ",".join(arms), "--runs", str(n), "--driver", "claude", "--suite-id", SUITE_ID, "--seed", str(SEED),
             "--model", MODEL, "--claude-bin", "$CLAUDE_BIN", "--klatch-bin", "$KLATCH_BIN", "--klatch-commit", "$KLATCH_COMMIT",
             "--logs-dir", "$LOGS_DIR", "--max-run-usd", "%g" % run_cap, "--max-suite-usd", "%g" % suite_cap,
             "--max-turns", str(caps["max_turns_per_agent"]), "--wall-s", str(caps["wall_s"]),
             "--arm-text-version", ARM_TEXT_VERSION, "--budget-approved-in", "$APPROVAL_FILE",
             "--plan-spend-file", "$PLAN_SPEND_FILE", "--max-plan-usd", "$MAX_PLAN_USD"]
    record = spec["fixture"] + ("-" + variant if variant else "")
    return {"scenario": scn, "fixture": spec["fixture"], "variant": variant, "record_scenario": record, "arms": arms,
            "n_per_arm": n, "runs": runs, "cells": cells, "per_run_cap_usd": float("%g" % run_cap),
            "suite_cap_usd": float("%g" % suite_cap), "argv": argv, "dry_argv": argv + ["--dry-run"],
            "central": n * sum(c["per_run"] for c in cells), "low": n * sum(c["low"] for c in cells),
            "high": n * sum(c["high"] for c in cells)}


def commands():
    return [_command(scn, v) for scn, variants in SCENARIOS for v in variants]


def total_runs():
    return sum(c["runs"] for c in commands())


def totals():
    cs = commands()
    return {"runs": sum(c["runs"] for c in cs), **{k: sum(c[k] for c in cs) for k in ("central", "low", "high")}}


def sum_of_suite_caps():
    return sum(c["suite_cap_usd"] for c in commands())


def holm_family():
    """Tests in the Holm family by scenario (SPEC 15.5): one per K arm and baseline pair present, per scenario and variant."""
    fam = {}
    for c in commands():
        k = sum(1 for a in c["arms"] if a in KLATCH_ARMS)
        b = sum(1 for a in c["arms"] if a in BASELINES)
        fam[c["scenario"]] = fam.get(c["scenario"], 0) + k * b
    return fam


def approval_template():
    return {
        "approved_by": "<FILL: the name of the person who approves>",
        "approved_on": "<FILL: YYYY-MM-DD, not in the future>",
        "suite_budget_usd": "<FILL: USD, the figure the owner picks (SPEC 15.9); the ceiling of any one run.py call's suite cap>",
        "per_run_cap_usd": "<FILL: USD, not above the budget; the ceiling of any one run's cap>",
        "plan_budget_usd": "<FILL: USD, the cap over the whole M0 (all seven commands together), not below per_run_cap_usd; the owner "
                           "sets it after the pilot; run.py then needs --plan-spend-file (planspend.py init)>",
        "scope": "M0 baseline of SPEC section 15: S1, S2 (T-shared), S3, S4, S6 (claim and ask), S10 part 1, arms B0, B1, K1, K2 as listed, "
                 "Haiku 5.5, suite m0 (#1380)",
        "models": [MODEL],
        "expires_on": "<FILL: YYYY-MM-DD, the last valid day>",
    }


def approval_template_text():
    assert set(approval_template()) == set(approval.FIELDS + approval.OPTIONAL)
    assert tuple(k for k in approval_template() if k in approval.FIELDS) == approval.FIELDS
    return json.dumps(approval_template(), indent=2) + "\n"


def _table(cs):
    L = ["| # | Scenario | Cell | Arms | Runs | Per-run cap | Suite cap | Central | Band |", "|---|---|---|---|---|---|---|---|---|"]
    for i, c in enumerate(cs, 1):
        L.append("| %d | %s | %s | %s | %d | %.2f | %.2f | %.2f | %.2f to %.2f |" % (
            i, c["scenario"], c["record_scenario"], ",".join(c["arms"]), c["runs"], c["per_run_cap_usd"], c["suite_cap_usd"],
            c["central"], c["low"], c["high"]))
    t = totals()
    L.append("| | **Total** | | | %d | | %.2f | %.2f | %.2f to %.2f |" % (t["runs"], sum_of_suite_caps(), t["central"], t["low"], t["high"]))
    return L


def render():
    cs, t, fam = commands(), totals(), holm_family()
    L = ["# M0 runbook (#1380): printed, nothing is run", "",
         "Model %s, suite id %s, seed %d. Costs are from `m0_cost.py` (real runs where there are any, SPEC 8.1 planning figures "
         "elsewhere); the suite caps are 1.25 times the planning figure of the call (SPEC 8.1) and the per-run caps are the scenario "
         "files', both converted to this model by the cost ratio %g (SPEC 8.1). Both are proposals the owner may change."
         % (MODEL, SUITE_ID, SEED, round(m0_cost.cost_ratio("haiku"), 9)), "", "## Questions for the owner", ""]
    figures = budget_question_figures()
    qs = [QUESTIONS[0].format(**figures)] + list(QUESTIONS[1:])
    L += ["%d. %s" % (i, q % (len(cs) if "commands" in q else len(m0_cost.cells_without_real_data())) if "%d" in q else q) for i, q in enumerate(qs, 1)]
    L += ["", "## The plan", ""] + _table(cs)
    L += ["", "%d runs in %d commands; Holm family of %d primary tests (%s). Note: each run.py call enforces its own suite cap (the "
          "caps above sum to %.2f USD; the central estimate is %.2f USD). One cap spans them all: `--max-plan-usd` with the plan "
          "spend file (`planspend.py`), the figure of `plan_budget_usd` in the approval file." % (
              t["runs"], len(cs), sum(fam.values()), ", ".join("%s %d" % kv for kv in fam.items()), sum_of_suite_caps(), t["central"])]
    L += ["", "## Before the first command", "",
          "    # set once, in the shell that runs the commands (the API key stays in the environment, never in a file here)",
          "    # export ANTHROPIC_API_KEY=...  CLAUDE_BIN=$(command -v claude)  KLATCH_BIN=/absolute/path/to/klatch",
          "    # export KLATCH_COMMIT=...  LOGS_DIR=/some/dir/outside/the/repository  APPROVAL_FILE=/some/path/outside/the/repository.json",
          "    # export PLAN_SPEND_FILE=/some/path/outside/the/repository.json  MAX_PLAN_USD=<the plan budget the owner set>",
          "    python3 experiments/coordbench/preregister.py check",
          "    python3 experiments/coordbench/planspend.py init \"$PLAN_SPEND_FILE\"   # once; refuses to overwrite, a run never resets it", "",
          "Write the approval file (SPEC section 8) from the template below: the owner fills it in at run time and it is never committed.",
          "", "## Dry runs (print the plan and the estimate, start nothing)", ""]
    L += ["    " + RUN + " " + " ".join(quote(x) for x in c["dry_argv"]) for c in cs]
    L += ["", "## The paid runs, in this order (each needs the approval file and the signed pre-registration)", ""]
    for i, c in enumerate(cs, 1):
        L += ["    # %d. %s, %s: %d runs, central %.2f USD" % (i, c["scenario"], c["record_scenario"], c["runs"], c["central"]),
              "    " + RUN + " " + " ".join(quote(x) for x in c["argv"])]
    L += ["", "## After the last command", "",
          "    python3 experiments/coordbench/report.py experiments/coordbench/results/%s --check-ledger" % SUITE_ID,
          "    python3 experiments/coordbench/report.py experiments/coordbench/results/%s" % SUITE_ID,
          "", "A run that was invalid is rerun once with `rerun.py` (SPEC 15.4; pass it the plan flags too). Exit code 3 of a command means its "
          "suite cap or the plan cap was reached; `planspend.py show \"$PLAN_SPEND_FILE\"` prints the plan total.",
          "", "## Approval file template (`--approval-template FILE` writes it)", ""]
    L += ["    " + x for x in approval_template_text().splitlines()]
    return "\n".join(L) + "\n"


def main(argv=None):
    p = argparse.ArgumentParser(description="Print the M0 runbook (#1380). Nothing is run and no key is read.")
    p.add_argument("--approval-template", metavar="FILE", help="write the approval file template to FILE (never overwrites) and print nothing else")
    a = p.parse_args(argv)
    if a.approval_template:
        try:
            with open(a.approval_template, "x", encoding="utf-8") as f:
                f.write(approval_template_text())
        except OSError as e:
            print("m0_plan: cannot write %s: %s" % (a.approval_template, e), file=sys.stderr)
            return 2
        return 0
    sys.stdout.write(render())
    return 0


if __name__ == "__main__":
    sys.exit(main())
