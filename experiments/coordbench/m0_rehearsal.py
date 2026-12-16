#!/usr/bin/env python3
"""A rehearsal of the whole M0 set with fake agents (#1380): no model, no key, no spend.

    python3 experiments/coordbench/m0_rehearsal.py --klatch-bin PATH [--runs-per-arm N] [--jobs J] [--workdir DIR]

It takes the commands of `m0_plan.py` (the real scenarios, fixtures, arms and N), swaps the real driver for the fake one, points
every path into a temp work directory, runs them, then runs `report.py` over the results and checks that the pipeline held end to
end: every planned run left a record, the ledger matches the records, and the report's Holm family has the number of tests that
SPEC 15.5 states (19 at M0). Without --runs-per-arm each cell has its stated N (290 runs); a smaller N is for a quick pass.
The K arms need --klatch-bin (a built klatch); without it only the B arms are rehearsed, which is a partial rehearsal and says so.
Nothing here reads ~/.klatch or a credential; every store is under the work directory, which is removed afterwards unless
--workdir names it. Fake agents decide nothing about klatch: a pass proves the plumbing, not any result."""
import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile

import m0_plan
import report

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.append(os.path.dirname(HERE))  # experiments/, where the shared guard is
import orphan_guard  # noqa: E402
CLAUDE_ONLY = ("--model", "--claude-bin", "--klatch-commit", "--arm-text-version", "--budget-approved-in", "--max-run-usd",
               "--max-suite-usd", "--logs-dir", "--driver", "--plan-spend-file", "--max-plan-usd")
FAKE_WALL_S = 60
FAKE_CAPS =("5", "5000")  # per run and suite, USD: fake agents spend nothing, the caps only have to exist


def selected(klatch_bin):
    """The plan's commands with the arms the rehearsal can run (without a klatch binary, the B arms only)."""
    out = []
    for c in m0_plan.commands():
        arms = tuple(a for a in c["arms"] if klatch_bin or a.startswith("B"))
        if arms:
            out.append(dict(c, arms=arms, runs=c["n_per_arm"] * len(arms)))
    return out


def s4_fake_script(work):
    """S4's fixture has no fake script of its own (and adding one would change its pinned hash), so the rehearsal writes the one
    the S4 tests use (agents that ask, answer and finish) into the work directory and returns its path."""
    sys.path.insert(0, os.path.join(HERE, "tests"))
    try:
        import test_s4_scenario
    finally:
        sys.path.pop(0)
    path = os.path.join(work, "fake-s4.json")
    with open(path, "w") as f:
        json.dump({"agents": test_s4_scenario.good()}, f)
    return path


def fake_argv(c, results_dir, logs_dir, tmp_root, klatch_bin=None, runs_per_arm=None, fake_script=None):
    """The run.py arguments of plan command c with the fake driver and every path inside the work directory."""
    argv, i = [], 0
    src = c["argv"]
    while i < len(src):
        tok = src[i]
        if tok in CLAUDE_ONLY:
            i += 2
        elif tok == "--arm":
            argv += [tok, ",".join(c["arms"])]
            i += 2
        elif tok == "--runs":
            argv += [tok, str(runs_per_arm or c["n_per_arm"])]
            i += 2
        elif tok == "--klatch-bin":
            i += 2
        elif tok == "--wall-s":  # the S6 ask victim of the default fake script hangs until the wall time (its trigger is a turn count)
            argv += [tok, str(FAKE_WALL_S)]
            i += 2
        else:
            argv.append(tok)
            i += 1
    argv += ["--driver", "fake", "--results-dir", results_dir, "--logs-dir", logs_dir, "--tmp-root", tmp_root, "--poll-s", "0.2",
             "--max-run-usd", FAKE_CAPS[0], "--max-suite-usd", FAKE_CAPS[1], "--committed-facts"]
    if klatch_bin:
        argv += ["--klatch-bin", klatch_bin]
    if fake_script:
        argv += ["--fake-script", fake_script]
    return argv


def expected(cmds, runs_per_arm=None):
    """(records, Holm primary tests) the plan implies for these commands."""
    runs = sum((runs_per_arm or c["n_per_arm"]) * len(c["arms"]) for c in cmds)
    # the report pairs each K arm with each B arm, and, when a scenario has only one kind, each later arm with each earlier one
    return runs, sum(len(report.pairs_of(list(c["arms"]))) for c in cmds)


def _clean_env(work):
    env = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "LC_ALL", "TMPDIR")}
    env["HOME"] = os.path.join(work, "home")  # never the real home; no key is passed
    os.makedirs(env["HOME"], exist_ok=True)
    return env


def run_all(cmds, work, klatch_bin, runs_per_arm=None, jobs=4):
    """Run the commands (at most `jobs` at a time) into one results directory, each with its own logs and scratch directories.
    Returns {record scenario: exit code}."""
    results = os.path.join(work, "results")
    todo, live, codes = list(enumerate(cmds)), [], {}
    while todo or live:
        while todo and len(live) < jobs:
            n, c = todo.pop(0)
            tmp = os.path.join(work, "tmp-%d" % n)
            os.makedirs(tmp)
            script = s4_fake_script(work) if c["scenario"] == "S4" else None
            argv = fake_argv(c, results, os.path.join(work, "logs-%d" % n), tmp, klatch_bin, runs_per_arm, script)
            out = open(os.path.join(work, "run-%d.out" % n), "w")
            p = subprocess.Popen([sys.executable, os.path.join(HERE, "run.py")] + argv, stdout=out, stderr=subprocess.STDOUT,
                                 env=_clean_env(work))
            orphan_guard.guard(p.pid)  # #2941; run.py's own agents are guarded by run.py
            live.append((c, p, out))
        c, p, out = live.pop(0)
        codes[c["record_scenario"]] = p.wait()
        out.close()
    return codes


def count_records(results_dir):
    return sum(1 for _, _, names in os.walk(results_dir) for n in names if n.endswith(".json") and n != "suite.json")


def rehearse(work, klatch_bin=None, runs_per_arm=None, jobs=4):
    """Run the rehearsal in `work`; returns (ok, summary lines, the report analysis)."""
    cmds = selected(klatch_bin)
    want_runs, want_tests = expected(cmds, runs_per_arm)
    codes = run_all(cmds, work, klatch_bin, runs_per_arm, jobs)
    root = os.path.join(work, "results")
    lines, ok = [], True

    def check(label, got, want):
        nonlocal ok
        ok = ok and got == want
        lines.append("%s %s: %s (expected %s)" % ("ok  " if got == want else "FAIL", label, got, want))
    for name, code in sorted(codes.items()):
        # 1 means some run did not end ok (the default fake script of S6 ask never fires its kill trigger in B0); 2 and 3 are refusals
        check("exit code of %s is 0 or 1" % name, code if code in (0, 1) else "refused (%d)" % code, code if code in (0, 1) else 0)
    check("records", count_records(root), want_runs)
    check("ledger matches the records", report.main([root, "--check-ledger"]), 0)
    analysis_file = os.path.join(work, "analysis.json")
    check("report.py", report.main([root, "--json", analysis_file, "--out", os.path.join(work, "REPORT.md")]), 0)
    with open(analysis_file) as f:
        an = json.load(f)
    check("Holm primary tests (SPEC 15.5: 19 with every arm)", an["primary_tests_made"], want_tests)
    lines.append("     primary tests by scenario: " + ", ".join("%s %d" % (k, sum(1 for t in e["tests"] if t["primary"]))
                                                             for k, e in sorted(an["scenarios"].items())))
    check("invalid runs", an["invalid_runs"], 0)
    return ok, lines, an


def main(argv=None):
    p = argparse.ArgumentParser(description="Rehearse the whole M0 set with fake agents (#1380). No spend, no key.")
    p.add_argument("--klatch-bin", help="a built klatch (the K arms need it); without it only the B arms run")
    p.add_argument("--runs-per-arm", type=int, help="runs per arm and cell (default: each cell's stated N, 290 runs in all)")
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--workdir", help="keep everything here (default: a temp directory, removed afterwards)")
    a = p.parse_args(argv)
    work = a.workdir or tempfile.mkdtemp(prefix="m0-rehearsal-")
    os.makedirs(work, exist_ok=True)
    try:
        klatch = os.path.abspath(a.klatch_bin) if a.klatch_bin else None
        ok, lines, _ = rehearse(work, klatch, a.runs_per_arm, a.jobs)
    finally:
        if not a.workdir:
            shutil.rmtree(work, ignore_errors=True)
    print("\n".join(lines))
    if not a.klatch_bin:
        print("PARTIAL: no --klatch-bin, so K1 and K2 were not run and no K-against-baseline test exists")
    print("rehearsal %s" % ("passed" if ok else "FAILED"))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
