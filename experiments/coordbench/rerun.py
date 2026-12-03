#!/usr/bin/env python3
"""Print the command that reruns one invalid run, with its written reason (SPEC section 7.2; #1399 item 4).

    rerun.py RECORD.json --reason "the model API was down for the whole run" [--results-dir DIR]

The spec: an invalid run is kept, never edited, and rerun once with the same seed and a new run id that cites the invalid one.
This helper reads the invalid record and prints the run.py command for that rerun: the same scenario, arm and seed, one run,
a new suite id (<suite>-rerun1, then -rerun2 when that exists), and `--supersedes RUN_ID --rerun-reason TEXT`, which run.py
writes into the new record's `supersedes` and `notes`. It starts nothing and spends nothing: it appends no model flags, so add
the original run's `--model`, caps, `--klatch-bin` and (for a real run) `--budget-approved-in`, which stay the human's call.
A scenario that is a variant of a fixture needs `--variant` as the first run had it.

It refuses a run that is valid (a run is never marked invalid or rerun because its result is bad or surprising), a blank
reason, and a run that was already rerun. Exit codes: 0 printed, 2 refused."""
import argparse
import json
import os
import shlex
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


class RerunError(Exception):
    pass


def _load(path):
    try:
        with open(path) as f:
            rec = json.load(f)
    except (OSError, ValueError) as e:
        raise RerunError("cannot read the record %s: %s" % (path, e))
    for k in ("run_id", "milestone", "scenario", "arm", "seed", "valid"):
        if k not in rec:
            raise RerunError("the record lacks %s" % k)
    return rec


def _records(results_dir):
    for d, _, names in os.walk(results_dir):
        for n in names:
            if n.endswith(".json") and n != "suite.json":
                try:
                    with open(os.path.join(d, n)) as f:
                        rec = json.load(f)
                except (OSError, ValueError):
                    continue
                if isinstance(rec, dict):
                    yield rec


def _new_suite(results_dir, suite):
    n = 1
    while os.path.exists(os.path.join(results_dir, "%s-rerun%d" % (suite, n))):
        n += 1
    return "%s-rerun%d" % (suite, n)


def plan(record_path, reason, results_dir):
    """The run.py arguments of the rerun of the invalid run in record_path; RerunError when it must not be rerun."""
    if not (reason or "").strip():
        raise RerunError("a rerun needs a written --reason (why the harness or the environment, not the arms, broke the run)")
    rec = _load(record_path)
    if rec["valid"] is not False:
        raise RerunError("%s is valid: a run is never rerun because its result is bad or surprising" % rec["run_id"])
    if any(r.get("supersedes") == rec["run_id"] for r in _records(results_dir)):
        raise RerunError("%s was already rerun (SPEC 7.2: rerun once)" % rec["run_id"])
    return ["--fixture", rec["scenario"], "--arm", rec["arm"], "--runs", "1", "--seed", str(int(rec["seed"]) - 1),
            "--suite-id", _new_suite(results_dir, rec["milestone"]), "--results-dir", results_dir,
            "--supersedes", rec["run_id"], "--rerun-reason", reason.strip()]


def main(argv=None):
    p = argparse.ArgumentParser(description="print the command that reruns one invalid run")
    p.add_argument("record")
    p.add_argument("--reason", required=True)
    p.add_argument("--results-dir", default=os.path.join(HERE, "results"))
    a = p.parse_args(argv)
    try:
        args = plan(a.record, a.reason, os.path.abspath(a.results_dir))
    except RerunError as e:
        print("rerun.py: %s" % e, file=sys.stderr)
        return 2
    print("python3 -I %s %s" % (os.path.join(HERE, "run.py"), " ".join(shlex.quote(x) for x in args)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
