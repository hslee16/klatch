"""Held-out scenarios (#1462, SPEC section 16): the loader, the retirement ledger and the leak scanner.

The held-out directory (heldout/) holds fixtures/, checks/ and scenarios/ in the same layout as the dev set, plus retired.json
(the ledger of scenarios that were looked at in detail and so can never be held-out again). Only run.py --heldout NAME reads
them, and only in a suite whose id is release-<version>; a tuning run (--fixture NAME) of a held-out scenario is refused. The
seed of a held-out run is drawn at run time when not given and is always recorded. Nothing here reads a scenario's content:
the module lists names and checks files exist, so the discipline of section 16.2 holds for the code itself."""
import json
import os
import re
import secrets

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_DIR = os.path.join(HERE, "heldout")
RELEASE_SUITE = re.compile(r"^release-[0-9A-Za-z][0-9A-Za-z._-]*$")
TEXT_SUFFIXES = (".md", ".py", ".rs", ".json", ".toml", ".sh", ".txt", ".yml", ".yaml", ".ts", ".js")


class HeldoutError(Exception):
    pass


def is_release_suite(suite_id):
    return bool(RELEASE_SUITE.match(suite_id or ""))


def _names(path, suffix=None):
    try:
        entries = sorted(os.listdir(path))
    except OSError:
        return []
    if suffix:
        return [e[:-len(suffix)] for e in entries if e.endswith(suffix)]
    return [e for e in entries if os.path.isdir(os.path.join(path, e))]


def all_ids(heldout_dir):
    """The live held-out scenario ids: a fixture directory or a scenario file in the held-out directory."""
    return sorted(set(_names(os.path.join(heldout_dir, "fixtures"))) | set(_names(os.path.join(heldout_dir, "scenarios"), ".json")))


def _ledger_path(heldout_dir):
    return os.path.join(heldout_dir, "retired.json")


def _load_ledger(heldout_dir):
    try:
        with open(_ledger_path(heldout_dir)) as f:
            data = json.load(f)
    except FileNotFoundError:
        return []
    except (OSError, ValueError) as e:
        raise HeldoutError("cannot read %s: %s" % (_ledger_path(heldout_dir), e))
    if not isinstance(data, list) or not all(isinstance(x, dict) and x.get("scenario") for x in data):
        raise HeldoutError("%s must be a list of {scenario, retired_on, reason}" % _ledger_path(heldout_dir))
    return data


def retired_ids(heldout_dir):
    return {x["scenario"] for x in _load_ledger(heldout_dir)}


def retire(heldout_dir, name, reason, on):
    """Record that a held-out scenario was looked at in detail (SPEC 16.3). It can never be held-out again."""
    if not (reason or "").strip():
        raise HeldoutError("retiring %s needs a reason" % name)
    if name not in all_ids(heldout_dir):
        raise HeldoutError("no held-out scenario %s to retire" % name)
    ledger = _load_ledger(heldout_dir)
    if any(x["scenario"] == name for x in ledger):
        raise HeldoutError("%s is already retired" % name)
    ledger.append({"scenario": name, "retired_on": on, "reason": reason.strip()})
    with open(_ledger_path(heldout_dir), "w") as f:
        json.dump(ledger, f, indent=2)
        f.write("\n")


def name_problem(heldout_dir, name):
    """Why NAME cannot be run as a held-out scenario, or None."""
    if name in retired_ids(heldout_dir):
        return "held-out scenario %s is retired (it was looked at in detail, SPEC 16.3) and can never be held-out again" % name
    if name not in all_ids(heldout_dir):
        return "no held-out scenario %s in %s" % (name, heldout_dir)
    return None


def _inside(path, root):
    path, root = os.path.realpath(path), os.path.realpath(root)
    return path == root or path.startswith(root + os.sep)


def problem(a):
    """Why the held-out arguments are refused (exit 2), or None. Uses a.heldout, a.fixture, a.suite_id, a.heldout_dir."""
    hd = a.heldout_dir
    if a.heldout and a.fixture:
        return "give --fixture or --heldout, not both"
    if not a.heldout and not a.fixture:
        return "give --fixture or --heldout"
    if a.heldout:
        if not is_release_suite(a.suite_id):
            return "--heldout runs only in a release suite (--suite-id release-<version>), not %r (SPEC 16.2)" % a.suite_id
        try:
            return name_problem(hd, a.heldout)
        except HeldoutError as e:
            return str(e)
    if a.fixture in all_ids(hd) or any(_inside(d, hd) for d in (a.fixtures_dir, a.checks_dir, a.scenarios_dir)):
        return ("%r is a held-out scenario or a held-out directory: a tuning run never reads them; use --heldout in a "
                "release suite (SPEC 16.2)" % a.fixture)
    return None


def apply(a):
    """Point the run at the held-out directory and draw the seed (recorded by run.py). Dev runs keep the default seed."""
    a.heldout_run = bool(a.heldout)
    if a.heldout:
        a.fixture = a.heldout
        a.fixtures_dir = os.path.join(a.heldout_dir, "fixtures")
        a.checks_dir = os.path.join(a.heldout_dir, "checks")
        a.scenarios_dir = os.path.join(a.heldout_dir, "scenarios")
        if a.seed is None:
            a.seed = secrets.randbelow(2 ** 31)
    elif a.seed is None:
        a.seed = 1000


def leaks(roots, ids):
    """[(path, id)] for every text file under ROOTS that names a held-out id (SPEC 16.2: builders are not briefed)."""
    pats = [(i, re.compile(r"(?<![\w-])" + re.escape(i) + r"(?![\w-])")) for i in ids]
    hits = []
    for root in roots:
        for d, dirs, names in os.walk(root):
            dirs[:] = [x for x in dirs if x not in (".git", "target", "node_modules", "__pycache__")]
            for n in names:
                if not n.endswith(TEXT_SUFFIXES):
                    continue
                p = os.path.join(d, n)
                try:
                    with open(p, errors="replace") as f:
                        text = f.read()
                except OSError:
                    continue
                hits += [(p, i) for i, pat in pats if pat.search(text)]
    return hits
