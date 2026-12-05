#!/usr/bin/env python3
"""Arm-stripped review packets for the real-work replication (#1465): a reviewer reads a finished change and cannot tell which
arm produced it.

    python3 experiments/coordbench/blind.py build --plan PLAN.json --changes DIR --seed N --out PACKETS --key KEY.json
                                                  [--marker TEXT ...] [--trace-path REGEX ...]

DIR holds one JSON file per finished change: {"ticket": N, "arm": ARM, "branch": B, "members": [...], "commits":
[{"subject", "body"}], "diff": UNIFIED_DIFF}. For each, the packet keeps the commit subjects and bodies and the diff, and takes out:

  * arm names (from the plan), the branch name and the member names, case-insensitively, wherever they occur, file paths too;
  * klatch traces: the diff of every file under a trace path (.klatch/, .claude/, .mcp.json by default), and the lines of a
    commit message that are room messages (`room:`, `[room ...]`, `klatch say|post|read|claim|...`, `parked:`);
  * commit trailers (Co-Authored-By, Signed-off-by, Reviewed-by and the like, and the Claude Code generated-with line).

The packet is then checked against every marker; a leak refuses the whole build and writes nothing. The packets are named R01,
R02, ... in a seeded random order, carry no ticket number of their own, and the key (packet to ticket and arm, the seed and the
plan hash) goes to a separate file that must not sit in the packet directory. Nothing is overwritten. Limits, said plainly: this
removes labels and traces, not style; a reviewer can still guess an arm from how a change reads, and a leak test can only find
the markers it is given. Standard library only; no model call."""
import argparse
import json
import os
import random
import re
import sys

import pair

SCHEMA = 1
REMOVED = "[removed]"
DEFAULT_TRACE_PATHS = [r"(^|/)\.klatch(/|$)", r"(^|/)\.claude(/|$)", r"(^|/)\.mcp\.json$"]
ROOM_LINE = re.compile(r"^\s*(room:|\[room\b|klatch\s+(say|post|read|claim|release|wait|park|ask|answer)\b|parked:|status room\b)",
                       re.IGNORECASE)
TRAILER_KEYS = ("co-authored-by", "signed-off-by", "reviewed-by", "acked-by", "tested-by", "reported-by", "suggested-by",
                "helped-by", "cc", "change-id", "generated-by")
KNOWN_TRAILER = re.compile(r"^\s*(%s)\s*:" % "|".join(TRAILER_KEYS), re.IGNORECASE)
GENERATED_WITH = re.compile(r"generated with \[?claude code", re.IGNORECASE)
TRAILER_SHAPE = re.compile(r"^[A-Za-z][A-Za-z0-9]*(-[A-Za-z0-9]+)+:\s+\S")


class BlindError(Exception):
    pass


def _check_markers(markers):
    out = []
    for m in markers:
        if not isinstance(m, str) or not m.strip():
            raise BlindError("a marker must be a non-empty string, got %r" % (m,))
        if m.lower() in REMOVED.lower():
            raise BlindError("marker %r occurs inside the removal token %r and could not be removed" % (m, REMOVED))
        if m not in out:
            out.append(m)
    return out


def redact(text, markers):
    """Replace every occurrence of every marker (case-insensitive, substrings included, longest marker first)."""
    ms = sorted(set(markers), key=lambda m: (-len(m), m))
    if not ms:
        return text
    return re.sub("|".join(re.escape(m) for m in ms), REMOVED, text, flags=re.IGNORECASE)


def leaks(text, markers):
    """The markers (as given) still present in text, case-insensitively."""
    low = text.lower()
    return [m for m in markers if m and m.lower() in low]


def strip_trailers(message):
    lines = [ln for ln in message.split("\n") if not KNOWN_TRAILER.match(ln) and not GENERATED_WITH.search(ln)]
    # a last paragraph made only of hyphenated key: value lines is a trailer block whatever the keys
    while lines and not lines[-1].strip():
        lines.pop()
    start = len(lines)
    while start > 0 and lines[start - 1].strip():
        start -= 1
    if start < len(lines) and start > 0 and all(TRAILER_SHAPE.match(ln) for ln in lines[start:]):
        lines = lines[:start]
    return "\n".join(lines).rstrip("\n") + "\n"


def strip_room_lines(message):
    return "\n".join(ln for ln in message.split("\n") if not ROOM_LINE.match(ln))


def drop_trace_files(diff, patterns):
    regs = [re.compile(p) for p in patterns]
    keep, drop = [], False
    for ln in diff.split("\n"):
        if ln.startswith("diff --git "):
            paths = re.findall(r"[ab]/(\S+)", ln)
            drop = any(r.search(p) for r in regs for p in paths)
        if not drop:
            keep.append(ln)
    return "\n".join(keep)


def blind_change(change, markers, trace_paths=None):
    """The packet text of one change; BlindError when any marker (or the change's own branch and members) is left."""
    own = ([change["branch"]] if change.get("branch") else []) + list(change.get("members", []))
    ms = _check_markers(list(markers) + own)
    paths = DEFAULT_TRACE_PATHS if trace_paths is None else trace_paths
    parts = ["# Change for review", "", "## Commits", ""]
    for c in change.get("commits", []):
        body = strip_trailers(strip_room_lines(c.get("body") or "")).strip()
        parts.append("- " + redact(c.get("subject", ""), ms))
        if body:
            parts.extend("    " + ln if ln else "" for ln in redact(body, ms).split("\n"))
    parts += ["", "## Diff", "", redact(drop_trace_files(change.get("diff", ""), paths), ms).rstrip("\n"), ""]
    text = "\n".join(parts)
    left = leaks(text, ms)
    if left:
        raise BlindError("the packet still contains %s" % ", ".join(repr(m) for m in left))
    return text


def build_packets(changes, plan, plan_sha, seed, out_dir, key_path, extra_markers=(), trace_paths=None):
    """Write one packet per change into out_dir and the key to key_path; all or nothing, never overwriting."""
    pair.check_plan(plan)
    if not isinstance(seed, int) or isinstance(seed, bool):
        raise BlindError("the seed must be an integer and is recorded in the key")
    arm_of = {t["number"]: t["arm"] for p in plan["pairs"] for t in p["tickets"]}
    out_abs, key_abs = os.path.abspath(out_dir), os.path.abspath(key_path)
    if key_abs.startswith(out_abs + os.sep):
        raise BlindError("the key must not be inside the packet directory")
    if os.path.exists(out_abs) or os.path.exists(key_abs):
        raise BlindError("the packet directory or the key exists already; nothing is overwritten")
    seen = set()
    for c in changes:
        t = c.get("ticket")
        if t not in arm_of:
            raise BlindError("a change is for ticket %r, which is not in the plan" % (t,))
        if c.get("arm") != arm_of[t]:
            raise BlindError("the change for ticket %s says arm %r, the plan says %r" % (t, c.get("arm"), arm_of[t]))
        if t in seen:
            raise BlindError("two changes for ticket %s" % t)
        seen.add(t)
    markers = list(plan["arms"]) + list(extra_markers)
    ordered = sorted(changes, key=lambda c: c["ticket"])
    random.Random(seed).shuffle(ordered)
    texts = [(c, blind_change(c, markers, trace_paths)) for c in ordered]  # any leak raises before a file is written
    os.makedirs(out_abs)
    keyed = {}
    for i, (c, text) in enumerate(texts, 1):
        pid = "R%02d" % i
        with open(os.path.join(out_abs, pid + ".md"), "w", encoding="utf-8") as f:
            f.write(text)
        keyed[pid] = {"ticket": c["ticket"], "arm": c["arm"]}
    fd = os.open(key_abs, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump({"schema": SCHEMA, "seed": seed, "plan_sha256": plan_sha, "packets": keyed}, f, indent=2, sort_keys=True)
        f.write("\n")


def main(argv=None):
    ap = argparse.ArgumentParser(description="build arm-stripped review packets")
    sub = ap.add_subparsers(dest="cmd", required=True)
    b = sub.add_parser("build")
    b.add_argument("--plan", required=True)
    b.add_argument("--changes", required=True, help="a directory of one JSON file per finished change")
    b.add_argument("--seed", type=int, required=True)
    b.add_argument("--out", required=True)
    b.add_argument("--key", required=True)
    b.add_argument("--marker", action="append", default=[])
    b.add_argument("--trace-path", action="append", default=None, help="regex; replaces the defaults when given")
    a = ap.parse_args(argv)
    try:
        with open(a.plan, encoding="utf-8") as f:
            plan = json.load(f)
        changes = []
        for name in sorted(os.listdir(a.changes)):
            if name.endswith(".json"):
                with open(os.path.join(a.changes, name), encoding="utf-8") as f:
                    changes.append(json.load(f))
        build_packets(changes, plan, pair.plan_sha256(a.plan), a.seed, a.out, a.key, a.marker, a.trace_path)
    except (BlindError, pair.PairError, OSError, ValueError) as e:
        print("blind.py: %s" % e, file=sys.stderr)
        return 2
    print("wrote %d packets to %s and the key to %s" % (len(changes), a.out, a.key))
    return 0


if __name__ == "__main__":
    sys.exit(main())
