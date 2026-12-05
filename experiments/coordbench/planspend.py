#!/usr/bin/env python3
"""The whole-plan spend file (#1380, owner decision 2026-12-05): one running total of what every run.py call of a plan has spent.

    python3 experiments/coordbench/planspend.py init FILE     create the file at zero (refuses when it exists)
    python3 experiments/coordbench/planspend.py show FILE     print the total and the entries

Each run.py call enforces its own suite cap and starts its own spend count at 0, so no cap spans the commands of the M0 plan. With
`--plan-spend-file FILE --max-plan-usd N` a call reads the total from this file before every run, refuses to start a run whose
per-run cap could take the total above N (exit code 3, as for the suite cap) and adds each finished run's spend to the file.
The file is made once, by `init`; a missing or corrupt file is refused (exit 2) and never recreated or reset, because a reset
would hide what was spent. The file is outside the repository, with the approval file. Run the calls one after another: the
update is locked and atomic, but a run that is still in progress is counted only when it ends. Standard library only."""
import fcntl
import json
import math
import os
import sys
import tempfile
import time

SCHEMA = 1


class PlanSpendError(Exception):
    pass


def _number(v):
    return not isinstance(v, bool) and isinstance(v, (int, float)) and math.isfinite(v)


def _parse(path):
    try:
        with open(path, encoding="utf-8") as f:
            d = json.load(f, parse_constant=lambda c: float("nan"))
    except FileNotFoundError:
        raise PlanSpendError("plan spend file %s does not exist (make it once with: planspend.py init FILE); it is never created "
                             "or reset by a run" % path)
    except (OSError, ValueError) as e:
        raise PlanSpendError("plan spend file %s cannot be read as JSON (%s); fix or restore it, it is never reset by a run"
                             % (path, e.__class__.__name__))
    if not isinstance(d, dict) or d.get("schema") != SCHEMA:
        raise PlanSpendError("plan spend file %s is not a schema %d plan spend file" % (path, SCHEMA))
    if not _number(d.get("spent_usd")) or d["spent_usd"] < 0:
        raise PlanSpendError("plan spend file %s: spent_usd must be a number, 0 or more" % path)
    if not isinstance(d.get("entries"), list):
        raise PlanSpendError("plan spend file %s: entries must be a list" % path)
    return d


def load(path):
    """The file's content (spent_usd, entries); PlanSpendError when it is missing or corrupt."""
    return _parse(path)


def _write(path, d):
    fd, tmp = tempfile.mkstemp(prefix=".plan-spend-", dir=os.path.dirname(os.path.abspath(path)))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(d, f, indent=2, sort_keys=True)
            f.write("\n")
            f.flush()
            os.fsync(f.fileno())
        os.chmod(tmp, 0o600)
        os.replace(tmp, path)
    except BaseException:
        if os.path.exists(tmp):
            os.unlink(tmp)
        raise


def init(path):
    """Create the file at zero. Refuses when something is already there (exclusive create)."""
    try:
        with open(path, "x", encoding="utf-8") as f:
            json.dump({"schema": SCHEMA, "spent_usd": 0.0, "entries": []}, f, indent=2, sort_keys=True)
            f.write("\n")
    except FileExistsError:
        raise PlanSpendError("plan spend file %s already exists; init never overwrites (delete it yourself to start a new plan)" % path)
    except OSError as e:
        raise PlanSpendError("cannot create %s: %s" % (path, e))
    os.chmod(path, 0o600)


def add(path, usd, label):
    """Add usd to the total under a lock; the file must exist and be valid. Returns the new total."""
    if not _number(usd) or usd < 0:
        raise PlanSpendError("a spend of %r USD cannot be added" % (usd,))
    _parse(path)  # refused before the lock file is made
    with open(path + ".lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        d = _parse(path)
        d["spent_usd"] = round(d["spent_usd"] + usd, 6)
        d["entries"].append({"label": label, "usd": round(usd, 6),
                             "at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())})
        _write(path, d)
        return d["spent_usd"]


class PlanLedger:
    """What one run.py call holds: the file, the cap over the whole plan, and the two questions the suite asks."""

    def __init__(self, path, max_usd):
        self.path, self.max_usd = path, float(max_usd)

    def spent(self):
        return load(self.path)["spent_usd"]

    def remaining(self):
        return self.max_usd - self.spent()

    def add(self, usd, label):
        return add(self.path, usd, label)


def main(argv=None):
    argv = list(sys.argv[1:] if argv is None else argv)
    if len(argv) != 2 or argv[0] not in ("init", "show"):
        print("usage: planspend.py init FILE | show FILE", file=sys.stderr)
        return 2
    try:
        if argv[0] == "init":
            init(argv[1])
            print("created %s at 0.00 USD" % argv[1])
        else:
            d = load(argv[1])
            print("%.4f USD spent over %d entries" % (d["spent_usd"], len(d["entries"])))
            for e in d["entries"]:
                print("  %s  %.4f  %s" % (e.get("at", "?"), e.get("usd", 0.0), e.get("label", "")))
    except PlanSpendError as e:
        print("planspend: %s" % e, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
