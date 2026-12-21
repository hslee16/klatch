#!/usr/bin/env python3
"""The pre-registration record of the M0 runs (#1466; SPEC section 15).

A paid run (run.py --driver claude) is refused unless a record exists, written by the owner with

    python3 experiments/coordbench/preregister.py sign --name "OWNER NAME"

The record is one JSON file (default `results/preregistration.json`, beside the ledger; it is not committed, like the budget
approval). It holds the sha256 of SPEC section 15 as it stood at sign-off, the owner's name and date, the metric version and the
fixture and checker hashes of every scenario fixture, all computed here (fixhash.py), never typed. run.py recomputes the section hash,
the metric version and the hash of the fixture it is about to run, and refuses when any differs: a change after sign-off needs a new
`sign`, which records a new date. `sign` refuses while the section still holds `TO DECIDE (owner)` or is still marked DRAFT.

The record says only that the section was frozen by a named person on a date. What the section freezes is in SPEC.md.
"""
import argparse
import datetime
import hashlib
import json
import os
import re
import sys

import metricver

HERE = os.path.dirname(os.path.abspath(__file__))
HEADING = "## 15. Pre-registration of the M0 runs"
SCHEMA = 1
FIELDS = ("section_sha256", "signed_by", "signed_on", "metric_version", "fixtures")
OPEN_MARK = "TO DECIDE (owner)"
SIGN_HINT = "python3 experiments/coordbench/preregister.py sign --name NAME"


class PreregError(Exception):
    pass


def _read(spec_path):
    try:
        with open(spec_path, encoding="utf-8") as f:
            return f.read()
    except OSError as e:
        raise PreregError("pre-registration: cannot read %s: %s" % (spec_path, e))


def section_text(spec_path):
    """SPEC section 15: from its heading line to the next level-2 heading (or the end of the file), trailing blank lines dropped."""
    text = _read(spec_path)
    start = text.find("\n" + HEADING)
    start = 0 if text.startswith(HEADING) else (start + 1 if start >= 0 else -1)
    if start < 0:
        raise PreregError("pre-registration: SPEC.md has no section headed %r" % HEADING)
    nxt = re.search(r"^## ", text[start + len(HEADING):], re.M)
    end = start + len(HEADING) + nxt.start() if nxt else len(text)
    return text[start:end].rstrip() + "\n"


def section_sha256(spec_path):
    return hashlib.sha256(section_text(spec_path).encode("utf-8")).hexdigest()


def open_items(text):
    """How many numbers the section still leaves to the owner."""
    return text.count(OPEN_MARK)


def _scenario_names(scn):
    """The variants a scenario file lists, behind the base one (None)."""
    variants = scn.get("variants")
    return [None] + (list(variants) if variants else [])


def _scenario_hashes(path, fixtures_dir, checks_dir):
    """{fixture name: hashes} for one scenario file: its fixture and each variant that exists."""
    import fixture as fixture_mod
    with open(path) as f:
        scn = json.load(f)
    out = {}
    for variant in _scenario_names(scn):
        try:
            fx = fixture_mod.Fixture(scn["fixture"], fixtures_dir, checks_dir, variant=variant)
        except fixture_mod.FixtureError:
            continue
        out[fx.name] = {"sha256": fx.sha256(), "checker_sha256": fx.checker_sha256()}
    return out


def fixture_hashes(scenarios_dir=None, fixtures_dir=None, checks_dir=None):
    """{fixture name: {sha256, checker_sha256}} for every scenario file's fixture and each of its variants (fixhash.py)."""
    scenarios_dir = scenarios_dir or os.path.join(HERE, "scenarios")
    out = {}
    for name in sorted(os.listdir(scenarios_dir)):
        if name.endswith(".json"):
            out.update(_scenario_hashes(os.path.join(scenarios_dir, name), fixtures_dir, checks_dir))
    return out


def _signing_date(on):
    """The sign-off date as given, or today's; PreregError unless it is YYYY-MM-DD."""
    on = on or datetime.date.today().isoformat()
    try:
        if len(on) != 10:
            raise ValueError(on)
        datetime.date.fromisoformat(on)
    except ValueError:
        raise PreregError("pre-registration: the date must be YYYY-MM-DD, got %r" % (on,))
    return on


def _refuse_open_section(text):
    """PreregError while the section still has numbers to decide or a DRAFT marking."""
    n = open_items(text)
    if n:
        raise PreregError("pre-registration: SPEC section 15 still has %d number(s) marked %s; fill them in, remove the DRAFT "
                          "marking, commit, then sign" % (n, OPEN_MARK))
    if re.search(r"\bDRAFT\b", text):
        raise PreregError("pre-registration: SPEC section 15 is still marked DRAFT; the owner removes the marking when signing off")


def sign(spec_path, out_path, name, on=None, fixtures=None):
    """Write the record. Raises PreregError (nothing written) for a blank name, a bad date, or a section that is still open."""
    if not isinstance(name, str) or not name.strip():
        raise PreregError("pre-registration: --name must be the owner's name (non-empty)")
    on = _signing_date(on)
    text = section_text(spec_path)
    _refuse_open_section(text)
    rec = {"schema": SCHEMA, "section_sha256": hashlib.sha256(text.encode("utf-8")).hexdigest(), "signed_by": name.strip(),
           "signed_on": on, "metric_version": metricver.METRIC_VERSION,
           "fixtures": fixtures if fixtures is not None else fixture_hashes()}
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    with open(out_path, "w") as f:
        json.dump(rec, f, indent=2, sort_keys=True)
        f.write("\n")
    return rec


def _plan_text(doc):
    """The text of a plan document, refused while it holds a number to decide or a DRAFT marking."""
    text = _read(doc)
    _refuse_open_plan(text, doc)
    return text


def _refuse_open_plan(text, doc):
    if open_items(text):
        raise PreregError("pre-registration: %s still has %d number(s) marked %s; fill them in, then sign" % (
            os.path.basename(doc), open_items(text), OPEN_MARK))
    if re.search(r"\bDRAFT\b", text):
        raise PreregError("pre-registration: %s is still marked DRAFT; the owner removes the marking when signing off" %
                          os.path.basename(doc))


def sign_plan(doc_path, out_path, name, on=None, fixtures=None):
    """Write a plan-scoped record (#3060): the hash of one plan document, the owner's name and date, the metric version and the
    hashes of the fixtures of that plan only. `fixtures` is the list of fixture names the plan covers. A run of any other fixture
    is refused. Raises PreregError (nothing written) for a blank name, a bad date, a missing or open plan, or an unknown fixture."""
    if not isinstance(name, str) or not name.strip():
        raise PreregError("pre-registration: --name must be the owner's name (non-empty)")
    on = _signing_date(on)
    text = _plan_text(doc_path)
    if not fixtures:
        raise PreregError("pre-registration: a plan record names the fixtures it covers (--fixture NAME, repeatable)")
    import fixture as fixture_mod
    pinned = {}
    for fx_name in fixtures:
        try:
            fx = fixture_mod.Fixture(fx_name)
        except fixture_mod.FixtureError as e:
            raise PreregError("pre-registration: fixture %s: %s" % (fx_name, e))
        pinned[fx.name] = {"sha256": fx.sha256(), "checker_sha256": fx.checker_sha256()}
    rec = {"schema": SCHEMA, "section_sha256": hashlib.sha256(text.encode("utf-8")).hexdigest(), "signed_by": name.strip(),
           "signed_on": on, "metric_version": metricver.METRIC_VERSION, "fixtures": pinned,
           "plan": {"doc": os.path.basename(doc_path), "path": os.path.abspath(doc_path)}}
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    with open(out_path, "w") as f:
        json.dump(rec, f, indent=2, sort_keys=True)
        f.write("\n")
    return rec


def _read_record(path):
    """The parsed JSON of the record, or the PreregError for a missing or unparseable file."""
    try:
        with open(path) as f:
            return json.load(f)
    except OSError:
        raise PreregError("no pre-registration record at %s; the owner signs SPEC section 15 first: %s" % (path, SIGN_HINT))
    except ValueError as e:
        raise PreregError("the pre-registration record %s is not valid JSON (%s); the owner signs again: %s" % (path, e, SIGN_HINT))


def load(path):
    """The record, or a PreregError naming what to do."""
    rec = _read_record(path)
    missing = [k for k in FIELDS if not isinstance(rec, dict) or k not in rec]
    if missing:
        raise PreregError("the pre-registration record %s lacks %s; the owner signs again: %s" % (path, ", ".join(missing), SIGN_HINT))
    return rec


def _fixture_problem(rec, who, fixture):
    """Why the fixture about to run no longer matches what the record pinned for its name, or None."""
    pinned = (rec.get("fixtures") or {}).get(fixture.name)
    if not pinned:
        return None
    if fixture.sha256() != pinned.get("sha256"):
        return "pre-registration: the fixture %s changed after sign-off (%s); the owner signs again: %s" % (
            fixture.name, who, SIGN_HINT)
    if fixture.checker_sha256() != pinned.get("checker_sha256"):
        return "pre-registration: the checker of fixture %s changed after sign-off (%s); the owner signs again: %s" % (
            fixture.name, who, SIGN_HINT)
    return None


def problem(path, spec_path=None, fixture=None):
    """Why a paid run is refused (a sentence that says what to do), or None when the record exists and nothing it froze has changed.
    `fixture` is the Fixture about to run; when the record has its name, its hashes must still match."""
    spec_path = spec_path or os.path.join(HERE, "SPEC.md")
    try:
        rec = load(path)
        now = section_sha256(spec_path)
    except PreregError as e:
        return str(e)  # every message names the pre-registration and, where the owner can act, the sign command
    who = "signed by %s on %s" % (rec["signed_by"], rec["signed_on"])
    if rec.get("plan"):
        return _plan_problem(rec, who, fixture)
    if now != rec["section_sha256"]:
        return ("pre-registration: SPEC section 15 changed after sign-off (%s); revert the change or the owner signs again: %s"
                % (who, SIGN_HINT))
    if rec["metric_version"] != metricver.METRIC_VERSION:
        return ("pre-registration: the metric version is now %s, the record (%s) froze %s; the owner signs again: %s"
                % (metricver.METRIC_VERSION, who, rec["metric_version"], SIGN_HINT))
    return None if fixture is None else _fixture_problem(rec, who, fixture)


def _plan_problem(rec, who, fixture):
    """Why a run is refused under a plan-scoped record, or None: the plan document must still hash to what was signed, the metric
    version must match, and the fixture about to run must be one the plan pinned (an unpinned fixture is not part of the plan)."""
    try:
        doc = os.path.join(HERE, rec["plan"].get("doc", ""))  # the document beside this script; the signed path when it is not there
        now = hashlib.sha256(_read(doc if os.path.isfile(doc) else rec["plan"].get("path", "")).encode("utf-8")).hexdigest()
    except PreregError as e:
        return str(e)
    if now != rec["section_sha256"]:
        return "pre-registration: the plan %s changed after sign-off (%s); revert the change or the owner signs again" % (
            rec["plan"].get("doc"), who)
    if rec["metric_version"] != metricver.METRIC_VERSION:
        return "pre-registration: the metric version is now %s, the record (%s) froze %s; the owner signs again" % (
            metricver.METRIC_VERSION, who, rec["metric_version"])
    if fixture is None:
        return None
    if fixture.name not in (rec.get("fixtures") or {}):
        return "pre-registration: fixture %s is not part of the plan %s (%s); this record covers only %s" % (
            fixture.name, rec["plan"].get("doc"), who, ", ".join(sorted(rec["fixtures"])))
    return _fixture_problem(rec, who, fixture)


def identity(path):
    """What a run record and the suite file keep of the record: the section hash, the signer and the date."""
    rec = load(path)
    return {"section_sha256": rec["section_sha256"], "signed_by": rec["signed_by"], "signed_on": rec["signed_on"]}


def main(argv=None):
    ap = argparse.ArgumentParser(description="sign SPEC section 15 (the pre-registration of the M0 runs, #1466)")
    sub = ap.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("sign", help="record the section hash, the signer and today's date (refused while a number is TO DECIDE)")
    s.add_argument("--name", required=True, help="the owner's name")
    s.add_argument("--spec", default=os.path.join(HERE, "SPEC.md"))
    s.add_argument("--out", default=os.path.join(HERE, "results", "preregistration.json"))
    s.add_argument("--on", help="the date, YYYY-MM-DD (default today)")
    s.add_argument("--plan", metavar="DOC", help="sign a plan document instead of SPEC section 15 (#3060); needs --fixture")
    s.add_argument("--fixture", action="append", default=[], help="a fixture the plan covers (repeatable; with --plan)")
    c = sub.add_parser("check", help="say whether the record still matches (exit 0) or why not (exit 2)")
    c.add_argument("--spec", default=os.path.join(HERE, "SPEC.md"))
    c.add_argument("--record", default=os.path.join(HERE, "results", "preregistration.json"))
    a = ap.parse_args(argv)
    if a.cmd == "check":
        why = problem(a.record, a.spec)
        print(why or "the pre-registration record matches SPEC section 15", file=sys.stderr if why else sys.stdout)
        return 2 if why else 0
    try:
        rec = (sign_plan(a.plan, a.out, a.name, a.on, a.fixture) if a.plan else sign(a.spec, a.out, a.name, a.on))
    except PreregError as e:
        print("preregister.py: %s" % e, file=sys.stderr)
        return 2
    print("signed: section sha256 %s by %s on %s, %d fixtures, metric version %s, written to %s" % (
        rec["section_sha256"], rec["signed_by"], rec["signed_on"], len(rec["fixtures"]), rec["metric_version"], a.out))
    return 0


if __name__ == "__main__":
    sys.exit(main())
