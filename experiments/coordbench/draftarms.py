#!/usr/bin/env python3
"""Draft arms (#1463): an arm text that is not in the pinned arms/ directory, run under the fake driver and parity-checked.

    python3 draftarms.py parity [--draft-arms-dir DIR] [--arm B2] [--tolerance 0.15]

`merge` copies arms/*.md and the draft files into one directory, so the harness reads the draft like any arm without arms/ changing
(run.py --draft-arms-dir). A draft file may not have the name of a file in arms/. `parity` runs the real check (arms/check_parity.py,
imported, never edited) with each draft arm counted as a base arm, on the merged copy; it covers the T-clone prompts (a draft has no
T-shared variant). Nothing here uses a model, the network or a credential; a draft cannot be run with real agents (run.py refuses)."""
import argparse
import os
import shutil
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
if os.path.join(HERE, "arms") not in sys.path:
    sys.path.insert(0, os.path.join(HERE, "arms"))
import check_parity as cp  # noqa: E402

DEFAULT_DRAFT_DIR = os.path.join(HERE, "arms-draft")


class DraftError(Exception):
    pass


def merge(arms_dir, draft_dir, dest):
    """Copy the *.md of arms_dir and draft_dir into dest (created) and return it; a draft file named like a pinned one is refused."""
    if not os.path.isdir(draft_dir):
        raise DraftError("no draft arms directory %s" % draft_dir)
    pinned = {n for n in os.listdir(arms_dir) if n.endswith(".md")}
    drafts = sorted(n for n in os.listdir(draft_dir) if n.endswith(".md"))
    shadow = [n for n in drafts if n in pinned]
    if shadow:
        raise DraftError("the draft %s would shadow a pinned file of arms/" % shadow[0])
    os.makedirs(dest, exist_ok=True)
    for n in sorted(pinned):
        shutil.copy(os.path.join(arms_dir, n), dest)
    for n in drafts:
        shutil.copy(os.path.join(draft_dir, n), dest)
    return dest


def parity(arms_dir, draft_dir, draft_arms, tolerance):
    """(problems, report lines) of the parity check with the draft arms counted as base arms."""
    tmp = tempfile.mkdtemp(prefix="cb-draft-parity-")
    saved = cp.BASE_ARMS
    try:
        merged = merge(arms_dir, draft_dir, os.path.join(tmp, "arms"))
        missing = [a for a in draft_arms if not os.path.exists(os.path.join(merged, a + ".md"))]
        if missing:
            return ["no draft arm text %s.md in %s" % (missing[0], draft_dir)], []
        cp.BASE_ARMS = saved + tuple(draft_arms)
        return cp.run_all(merged, tolerance)
    finally:
        cp.BASE_ARMS = saved
        shutil.rmtree(tmp, ignore_errors=True)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("command", choices=("parity",))
    ap.add_argument("--draft-arms-dir", default=DEFAULT_DRAFT_DIR)
    ap.add_argument("--arm", action="append", help="a draft arm (default B2); repeatable")
    ap.add_argument("--tolerance", type=float, default=0.15)
    a = ap.parse_args(argv)
    try:
        problems, report = parity(os.path.join(HERE, "arms"), a.draft_arms_dir, tuple(a.arm or ("B2",)), a.tolerance)
    except DraftError as e:
        print("draftarms.py: %s" % e, file=sys.stderr)
        return 2
    print("\n".join(report))
    if problems:
        print("\nFAIL")
        for p in problems:
            print("  - " + p)
        return 1
    print("\nOK: lengths, outline, common prompt, composition, klatch words and placeholders pass for the draft arm(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
