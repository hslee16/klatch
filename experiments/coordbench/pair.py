#!/usr/bin/env python3
"""Matched ticket pairs and a seeded assignment of one ticket of each pair to each arm (#1465, the real-work replication).

    python3 experiments/coordbench/pair.py plan TICKETS.json --seed N --out PLAN.json [--arms A B]

TICKETS.json is a list of {"number": N, "files": F, "lines": L}: the ticket and the size of its oracle test (files and lines).
Tickets are sorted by (lines, files, number) and neighbours are paired, which minimises the total size gap between the two
tickets of a pair. Then, for each pair, a generator seeded with SEED decides which of its two tickets goes to the first arm;
the other goes to the second. So every pair puts exactly one ticket in each arm and a pair is never assigned to one arm
alone. The seed is required (no default), is recorded in the plan, and the same seed and tickets give the same plan.

The plan file is written once, before any run, and is never rewritten (a second `plan` to the same path is refused). Its sha256
is what blind.py and analyze.py record, so a result can be tied to the plan it was run under. Which tickets, the host of the
experiment and the budget are the owner's decisions and are not made here. No model call, no network, standard library only."""
import argparse
import hashlib
import json
import os
import random
import sys

SCHEMA = 1
DEFAULT_ARMS = ("with-klatch", "without-klatch")


class PairError(Exception):
    pass


def _count(v):
    return isinstance(v, int) and not isinstance(v, bool) and v > 0


def _validate(tickets):
    if not isinstance(tickets, list) or not all(isinstance(t, dict) for t in tickets):
        raise PairError("tickets must be a list of objects")
    seen = set()
    for t in tickets:
        for k in ("number", "files", "lines"):
            if not _count(t.get(k)):
                raise PairError("ticket %r: %s must be a positive integer" % (t.get("number"), k))
        if t["number"] in seen:
            raise PairError("ticket %d is listed twice" % t["number"])
        seen.add(t["number"])
    if len(tickets) < 2 or len(tickets) % 2:
        raise PairError("an even number of tickets (at least 2) is needed to pair them, got %d" % len(tickets))


def make_pairs(tickets):
    """Neighbours in (lines, files, number) order, as lists of two ticket dicts; the input order does not matter."""
    _validate(tickets)
    ordered = sorted(({"number": t["number"], "files": t["files"], "lines": t["lines"]} for t in tickets),
                     key=lambda t: (t["lines"], t["files"], t["number"]))
    return [ordered[i:i + 2] for i in range(0, len(ordered), 2)]


def _arms(arms):
    arms = list(DEFAULT_ARMS if arms is None else arms)
    if len(arms) != 2 or any(not isinstance(a, str) or not a.strip() for a in arms) or arms[0] == arms[1]:
        raise PairError("exactly two distinct non-empty arm names are needed, got %r" % (arms,))
    return arms


def make_plan(tickets, seed, arms=None):
    if not isinstance(seed, int) or isinstance(seed, bool):
        raise PairError("the seed must be an integer (it is recorded and required), got %r" % (seed,))
    arms = _arms(arms)
    rng = random.Random(seed)
    pairs = []
    for i, two in enumerate(make_pairs(tickets), 1):
        flip = rng.randrange(2)
        tix = [dict(two[0], arm=arms[flip]), dict(two[1], arm=arms[1 - flip])]
        pairs.append({"pair": i, "tickets": tix,
                      "gap": {"files": abs(two[0]["files"] - two[1]["files"]), "lines": abs(two[0]["lines"] - two[1]["lines"])}})
    return {"schema": SCHEMA, "seed": seed, "arms": arms, "pairs": pairs}


def check_plan(plan):
    """Raise PairError unless every pair has two tickets, one in each arm, and no ticket appears twice."""
    arms = plan.get("arms")
    if not isinstance(arms, list) or len(arms) != 2 or arms[0] == arms[1]:
        raise PairError("the plan needs two distinct arms")
    seen = set()
    for p in plan.get("pairs", []):
        tix = p.get("tickets", [])
        if len(tix) != 2 or sorted(t.get("arm") for t in tix) != sorted(arms):
            raise PairError("pair %s does not put one ticket in each arm" % p.get("pair"))
        for t in tix:
            if t["number"] in seen:
                raise PairError("ticket %s is in the plan twice" % t["number"])
            seen.add(t["number"])
    if not seen:
        raise PairError("the plan has no pairs")


def plan_sha256(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def write_plan(plan, path):
    """Write the plan once (O_EXCL: an existing file is never touched) and return its sha256."""
    check_plan(plan)
    try:
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644)
    except FileExistsError:
        raise PairError("%s exists: a plan is written once, before the run, and never rewritten" % path)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(plan, f, indent=2, sort_keys=True)
        f.write("\n")
    return plan_sha256(path)


def main(argv=None):
    ap = argparse.ArgumentParser(description="match tickets in pairs and assign arms with a recorded seed")
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("plan", help="write the plan file")
    p.add_argument("tickets")
    p.add_argument("--seed", type=int, required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--arms", nargs=2, metavar=("FIRST", "SECOND"))
    a = ap.parse_args(argv)
    try:
        with open(a.tickets, encoding="utf-8") as f:
            tickets = json.load(f)
        plan = make_plan(tickets, a.seed, a.arms)
        digest = write_plan(plan, a.out)
    except (PairError, OSError, ValueError) as e:
        print("pair.py: %s" % e, file=sys.stderr)
        return 2
    print("wrote %s (%d pairs, seed %d, sha256 %s)" % (a.out, len(plan["pairs"]), a.seed, digest))
    return 0


if __name__ == "__main__":
    sys.exit(main())
