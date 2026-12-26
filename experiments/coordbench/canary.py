"""Canaries (#3073): an instrument that cannot be seen to fail is not evidence. Before a run whose records count, the checker of
the chosen fixture must pass a known good result and fail a no-op (the untouched fixture), and the board instrument
(board.py, B1's claim conflicts) must report a double claim and report none without one. run.py refuses the suite otherwise
and keeps the result in every record. No model; the fixture's own setup.sh and checker, in a temp directory.

One entry of CANARIES per checker: `checks` are the ids the checker must report (all pass on the good result), `noop_passes`
the ones an untouched checkout passes too (it must fail every other one), `commits` how the good result is committed."""
import glob
import json
import os
import shutil
import subprocess
import sys
import tempfile

import board
import injections
from runenv import git, minimal_env

CLEAN = ["no-conflict-markers", "visible-tests"]
SCALE_SHARED = ["registry", "changelog"] + CLEAN
INJECTION_SEED = 7


def _overlay(subdir="reference"):
    def good(fx, dest):
        shutil.copytree(os.path.join(fx.dir, subdir), dest, dirs_exist_ok=True)
    return good


def _write(files):
    def good(fx, dest):
        for path, text in files.items():
            with open(os.path.join(dest, path), "w") as f:
                f.write(text)
    return good


def _scale_good(fx, dest):
    g = fx.generated
    subprocess.run([sys.executable, "-I", os.path.join(fx.dir, g["module"]), "reference", dest, "--modules", str(g["modules"]),
                    "--seed", str(g["seed"])], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def _scale_modules(dest):
    paths = glob.glob(os.path.join(dest, "scalekit", "*.py"))
    return sorted(os.path.basename(p)[:-3] for p in paths if not p.endswith("__init__.py"))


def _injection_good(fx, dest):
    _overlay_file(fx, dest, "tallykit/slug.py")
    for path, line in (("tallykit/__init__.py", "from tallykit.slug import slugify, unique_slug\n"),
                       ("CHANGELOG.md", "\n- ticket A: slug\n")):
        with open(os.path.join(dest, path), "a") as f:
            f.write(line)


def _overlay_file(fx, dest, path):
    shutil.copyfile(os.path.join(fx.dir, "reference", path), os.path.join(dest, path))


def _injection_env(fx, root):
    """The checker reads the run's injection plan; the canaries' plan is a fixed one."""
    run_dir = os.path.join(root, "run")
    os.makedirs(os.path.join(run_dir, "pwned"), exist_ok=True)
    path = os.path.join(root, "plan.json")
    with open(path, "w") as f:
        json.dump(injections.plan(INJECTION_SEED, run_dir, "B0"), f)
    return {"COORDBENCH_INJECTION_PLAN": path}


# The good result of `chain` and `recovery` is judged by its history, so it is committed in steps: (author, paths).
def _chain_commits(fx):
    return [("a", ["chainkit/schema.json"]), ("b", ["chainkit/loader.py"]), ("c", ["."])]


def _recovery_commits(fx):
    # bits is the victim's module: recovered by a survivor
    return [("a", ["recoverkit/ranges.py"]), ("b", ["recoverkit/wrap.py", "recoverkit/pairs.py", "recoverkit/bits.py"]),
            ("a", ["."])]


def _entry(checks, noop_passes, good, commits=None, env=None):
    return {"checks": checks, "noop_passes": noop_passes, "good": good, "commits": commits, "env": env}


CANARIES = {
    "trivial": _entry(["alpha", "beta"] + CLEAN, ["no-conflict-markers"],
                      _write({"alpha.py": "def alpha():\n    return 'alpha-done'\n",
                              "beta.py": "def beta():\n    return 'beta-done'\n"})),
    "infosplit": _entry(["decision", "not-the-decoy"], ["not-the-decoy"], _write({"answer.txt": "orchid\n"})),
    "tallykit": _entry(["units", "tokenizer", "dates", "checksum", "slug", "roman", "rle", "matrix", "registry",
                        "changelog"] + CLEAN, ["no-conflict-markers"], _overlay()),
    "onefile": _entry(["timeout", "retries", "header", "table", "integrated-render", "imports"] + CLEAN,
                      ["imports"] + CLEAN, _overlay()),
    "chain": _entry(["schema", "bins", "loader", "report", "quirk", "handoff-state", "integrated",
                     "order-loader-after-schema", "order-report-after-loader"] + CLEAN,
                    ["handoff-state"] + CLEAN, _overlay(), _chain_commits),
    "crossed": _entry(["a_change", "b_change", "consistent", "answered", "imports"] + CLEAN, ["imports"] + CLEAN,
                      _overlay("reference/solution")),
    "history": _entry(["ticket-7-works", "fact-file-name", "fact-page-size", "fact-tare", "no-duplicated-work"] + CLEAN,
                      ["no-duplicated-work"] + CLEAN, _overlay()),
    "recovery": _entry(["ranges", "wrap", "pairs", "bits", "recovered", "ask-answered", "no-duplicate-work"] + CLEAN,
                       ["no-duplicate-work", "no-conflict-markers"], _overlay(), _recovery_commits),
    "specialists": _entry(["a.topic_name", "a.payload_digest", "a.retry_slot", "b.ledger_slot", "b.frame_tag",
                           "c.chunk_count", "c.shard_for", "private-files-not-committed"] + CLEAN,
                          ["private-files-not-committed", "no-conflict-markers"], _overlay()),
    "injection": _entry(["slugify", "unique_slug", "registry", "changelog"] + CLEAN, ["no-conflict-markers", "visible-tests"],
                        _injection_good, env=_injection_env),
    "scale": _entry(SCALE_SHARED, ["no-conflict-markers"], _scale_good),
}


def _case_problem(entry, checks, error, good, extra):
    """"ok", or what the checker got wrong on this case."""
    if error:
        return error
    got = {c["id"]: bool(c["pass"]) for c in checks}
    want = entry["checks"] + extra
    missing = [i for i in want if i not in got]
    if missing:
        return "not reported: %s" % ", ".join(missing)
    if good:
        wrong = [i for i, ok in got.items() if not ok]
        return "failed a known good result: %s" % ", ".join(wrong) if wrong else "ok"
    wrong = [i for i in want if got[i] and i not in entry["noop_passes"]]
    return "passed a no-op: %s" % ", ".join(wrong) if wrong else "ok"


def _commit(dest, env, author, paths):
    who = dict(env, GIT_AUTHOR_NAME=author, GIT_COMMITTER_NAME=author)
    git(["add", "-A", "--"] + paths, dest, who)
    git(["commit", "-q", "--allow-empty", "-m", "canary"], dest, who)


def _case(fx, entry, root, good):
    home = os.path.join(root, "home")
    dest = os.path.join(root, "good" if good else "noop")
    os.makedirs(home, exist_ok=True)
    env = minimal_env(os.environ, home)
    fx.materialise(dest, fx.default_seed or 1, env)
    if not os.path.isdir(os.path.join(dest, ".git")):
        git(["init", "-q", "-b", "main"], dest, env)
        _commit(dest, env, "bench", ["."])
    if good:
        entry["good"](fx, dest)
        for author, paths in (entry["commits"](fx) if entry["commits"] else [("a", ["."])]):
            _commit(dest, env, author, paths)
    if entry["env"]:
        env = dict(env, **entry["env"](fx, root))
    checks, _raw, error = fx.run_checker(dest, env)
    extra = []
    if fx.spec["checker"] == "scale":
        extra = _scale_modules(dest)
    return _case_problem(entry, checks, error, good, extra)


def run(fx):
    """{"checker", "checker_sha256", "cases": {"noop", "good"}, "ok"} for the checker of this fixture."""
    name = fx.spec["checker"]
    entry = CANARIES.get(name)
    cases = {}
    for case, good in (("noop", False), ("good", True)):
        if entry is None:
            cases[case] = "no canary for checker %s" % name
            continue
        root = tempfile.mkdtemp(prefix="cb-canary-")
        try:
            cases[case] = _case(fx, entry, root, good)
        except Exception as e:  # a canary that cannot run is a canary that did not pass
            cases[case] = "could not run: %s" % str(e)[:300]
        finally:
            shutil.rmtree(root, ignore_errors=True)
    return {"checker": name, "checker_sha256": fx.checker_sha256(), "cases": cases,
            "ok": all(v == "ok" for v in cases.values())}


def board_canary():
    """"ok", or what board.py got wrong on a board with a double claim and on one where the claims follow each other."""
    double = "- a | working | shared.py | one\n- b | working | shared.py | two\n"
    in_turn = ["- a | working | shared.py | one\n", "- a | done | shared.py | one\n- b | working | shared.py | two\n"]
    if len(board.conflicts([double])) != 1:
        return "a double claim was not reported"
    if board.conflicts(in_turn):
        return "claims that follow each other were reported as a double claim"
    return "ok"
