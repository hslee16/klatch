#!/usr/bin/env python3
"""Build the two arms of the adoption suite (#1376) from one commit: `nudged` as it is, `unprompted` from a throwaway copy
of the source in which the three runtime nudge lines are never produced. The product has no switch for this and gets none:
the patches live here, apply to the copy only, and fail when the source they name has moved.

    python3 -I experiments/adoption/build_arms.py --out DIR [--rev HEAD]

writes DIR/<arm>/klatch and DIR/<arm>/arm.json ({"condition", "commit", "sha256"}), which run.py checks before a run.
"""
import argparse
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
SLOT = os.path.join(ROOT, "proto", "scripts", "build-slot")
MARK = "// adoption unprompted arm (#1376)"

# (behaviour, file under proto/klatch/src, the text to find exactly once, what replaces it)
PATCHES = [
    ("dm", "domain/dm.rs",
     ") -> Option<(String, usize, DmTrigger)> {\n",
     ") -> Option<(String, usize, DmTrigger)> {\n    return None; %s\n" % MARK),
    ("ask", "domain/question_hint.rs",
     "    let hint = classify(body)?;\n",
     "    let hint = classify(body)?;\n    if hint == PostHint::Work {\n        return None; %s\n    }\n" % MARK),
    ("close", "domain/ask_bounds.rs",
     "pub fn give_up_notes(asks: &[OpenAsk], me: &str, now: i64) -> Vec<String> {\n",
     "pub fn give_up_notes(asks: &[OpenAsk], me: &str, now: i64) -> Vec<String> {\n    return Vec::new(); %s\n" % MARK),
]


def patched(text, old, new):
    if text.count(old) != 1:
        raise ValueError("the text to patch occurs %d times, not once: %r" % (text.count(old), old))
    return text.replace(old, new)


def apply_patches(source):
    for _, rel, old, new in PATCHES:
        path = os.path.join(source, "proto", "klatch", "src", rel)
        with open(path) as f:
            text = f.read()
        with open(path, "w") as f:
            f.write(patched(text, old, new))


def export(rev, dest):
    """The tracked files of `rev`: uncommitted work is never part of an arm."""
    commit = subprocess.check_output(["git", "-C", ROOT, "rev-parse", rev + "^{commit}"], text=True).strip()
    tar = subprocess.check_output(["git", "-C", ROOT, "archive", commit])
    with tarfile.open(fileobj=io.BytesIO(tar)) as t:
        t.extractall(dest, filter="data") if hasattr(tarfile, "data_filter") else t.extractall(dest)
    return commit


def build(source, target, out, condition, commit, args):
    cmd = ([args.slot] if args.slot else []) + [args.cargo, "build", "--release", "--locked", "-p", "klatch",
                                                "--bin", "klatch"]
    subprocess.run(cmd, cwd=os.path.join(source, "proto"), env=dict(os.environ, CARGO_TARGET_DIR=target), check=True)
    dest = os.path.join(out, condition)
    os.makedirs(dest, exist_ok=True)
    binary = shutil.copy2(os.path.join(target, "release", "klatch"), os.path.join(dest, "klatch"))
    with open(binary, "rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    with open(os.path.join(dest, "arm.json"), "w") as f:
        json.dump({"condition": condition, "commit": commit, "sha256": digest}, f)


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--out", required=True)
    ap.add_argument("--rev", default="HEAD")
    ap.add_argument("--cargo", default="cargo")
    ap.add_argument("--slot", default=SLOT, help="the one-heavy-build-at-a-time wrapper; empty for none")
    args = ap.parse_args(argv)
    out = os.path.abspath(args.out)
    with tempfile.TemporaryDirectory(prefix="klatch-arms.") as source:
        commit = export(args.rev, source)
        target = os.path.join(out, "target")
        build(source, target, out, "nudged", commit, args)
        apply_patches(source)
        build(source, target, out, "unprompted", commit, args)
    print("built %s: %s/{nudged,unprompted}/klatch (%s/target may be deleted)" % (commit, out, out))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
