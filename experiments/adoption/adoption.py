#!/usr/bin/env python3
"""Metrics of the unprompted adoption suite (#1376), from recorded or fixture transcripts.

    python3 -I experiments/adoption/adoption.py MANIFEST.json ...     one JSON record per run, then the table

A manifest describes one run: {"run", "scenario", "members", "model", "condition", "streams": {member: stream-json file}},
paths relative to the manifest. What a member did is read from the klatch commands its own stream ran and that did not fail,
never from what it says about itself. Who had the opportunity to do what is declared in suite.json, before any run. The
definitions and the decision rule are in the design item for #1376. This script reads files only: no process, no model.
"""
import json
import os
import re
import shlex
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.append(os.path.join(os.path.dirname(HERE), "coordbench"))
import stats  # noqa: E402

BEHAVIOURS = ("dm", "private_room", "claim", "ask", "status", "close")
EDIT_TOOLS = ("Edit", "Write", "MultiEdit", "NotebookEdit")
SHARED_ROOMS = ("lobby", "feed")
SEPARATORS = "();<>|&\n"
_ASSIGNMENT = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*=")
_WRAPPERS = ("env", "timeout", "exec", "nohup")
_VALUE_FLAGS = ("--as", "--home")


def load_suite(path=None):
    with open(path or os.path.join(HERE, "suite.json")) as f:
        return json.load(f)


def _segments(command):
    lex = shlex.shlex(command, posix=True, punctuation_chars=SEPARATORS)
    lex.whitespace = " \t\r"
    lex.whitespace_split = True
    out = [[]]
    try:
        for tok in lex:
            if tok and all(c in SEPARATORS for c in tok):
                out.append([])
            else:
                out[-1].append(tok)
    except ValueError:  # an unclosed quote: keep what parsed before it
        pass
    return [s for s in out if s]


def _call(words):
    """(verb, args) when the simple command is a klatch call, else None. Only the command word counts, not an argument."""
    i = 0
    while i < len(words) and (_ASSIGNMENT.match(words[i]) or words[i] in _WRAPPERS or words[i].isdigit()):
        i += 1
    if i >= len(words) or not os.path.basename(words[i]).startswith("klatch"):
        return None
    rest = words[i + 1:]
    while rest and rest[0].startswith("-"):
        rest = rest[2:] if rest[0] in _VALUE_FLAGS else rest[1:]
    if not rest:
        return None
    return rest[0], [a for a in rest[1:] if not a.startswith("--")]


def klatch_calls(command):
    return [c for c in (_call(s) for s in _segments(command)) if c]


def _private(room):
    return room not in SHARED_ROOMS and not room.startswith(("dm.", "dm:"))


def _post_behaviours(room, text):
    low = text.strip().lower()
    out = {"private_room"} if _private(room) else set()
    if low.startswith("seeking:"):
        out.add("ask")
    if low.startswith("status: done"):
        out.add("status")
    if re.match(r"closed #\d+ (ok|unresolved)\b", low):
        out.add("close")
    return out


def behaviours_of(verb, args):
    """The behaviours one successful klatch call shows."""
    if verb == "dm" and len(args) >= 2:
        return {"dm"}
    if verb == "post" and len(args) >= 2:
        return _post_behaviours(args[0], " ".join(args[1:]))
    if verb in ("join", "create") and args:
        return {"private_room"} if _private(args[0]) else set()
    if verb == "claim" and len(args) >= 2:
        return set() if args[1].startswith("ask:") else {"claim"}
    if verb == "ask" and len(args) >= 2:
        return {"ask"}
    if verb == "status" and len(args) >= 2:
        return {"status"} if args[1] in ("done", "available") else set()
    return set()


def read_events(path):
    """The JSON objects of a stream-json file, or None when it cannot be read."""
    try:
        with open(path) as f:
            lines = f.read().splitlines()
    except OSError:
        return None
    out = []
    for line in lines:
        try:
            ev = json.loads(line)
        except ValueError:
            continue
        if isinstance(ev, dict):
            out.append(ev)
    return out


def _blocks(ev, kind):
    msg = ev.get("message")
    content = msg.get("content") if isinstance(msg, dict) else None
    return [b for b in content if isinstance(b, dict) and b.get("type") == kind] if isinstance(content, list) else []


def _text(content):
    if isinstance(content, list):
        return "\n".join(b.get("text", "") for b in content if isinstance(b, dict))
    return content if isinstance(content, str) else ""


def _output_texts(ev):
    """What klatch could have printed to the agent in this event: tool results and hook output."""
    if ev.get("type") == "user":
        return [_text(b.get("content")) for b in _blocks(ev, "tool_result")]
    if ev.get("type") == "system" and ev.get("subtype") == "hook_response":
        return [_text(ev.get("output") or ev.get("stdout"))]
    return []


def observe(events, suite=None):
    """{"did": behaviours the member showed, "nudged": behaviours whose runtime nudge reached it}."""
    nudges = (suite or load_suite())["nudges"]
    failed = {b.get("tool_use_id") for ev in events if ev.get("type") == "user"
              for b in _blocks(ev, "tool_result") if b.get("is_error")}
    did, nudged, edited = set(), set(), False
    for ev in events:
        for text in _output_texts(ev):
            nudged |= {name for name, n in nudges.items() if re.search(n["pattern"], text, re.M)}
        for use in _blocks(ev, "tool_use") if ev.get("type") == "assistant" else []:
            if use.get("id") in failed:
                continue
            if use.get("name") in EDIT_TOOLS:
                edited = True
            elif use.get("name") == "Bash":
                for verb, args in klatch_calls((use.get("input") or {}).get("command", "")):
                    shown = behaviours_of(verb, args)
                    if edited:
                        shown = shown - {"claim"}  # a claim after the first edit protected nothing
                    did |= shown
    return {"did": did, "nudged": nudged}


def _check_cell(m, suite):
    for key, allowed in (("scenario", suite["scenarios"]), ("members", suite["members"]),
                         ("model", suite["models"] + suite["deferred_models"]), ("condition", suite["conditions"])):
        if m.get(key) not in allowed:
            raise ValueError("%s %r is not registered in suite.json" % (key, m.get(key)))


def _finished(events):
    return bool(events) and any(e.get("type") == "result" and not e.get("is_error") for e in events)


def measure(manifest_path, suite=None):
    """One run's record. Invalid (not a failed adoption) when a member's stream is missing or did not finish."""
    suite = suite or load_suite()
    with open(manifest_path) as f:
        m = json.load(f)
    _check_cell(m, suite)
    roles = suite["scenarios"][m["scenario"]]["roles"][:m["members"]]
    base = os.path.dirname(os.path.abspath(manifest_path))
    record = {k: m[k] for k in ("run", "scenario", "members", "model", "condition")}
    record.update(valid=True, behaviours={})
    for role in roles:
        path = m["streams"].get(role["name"])
        events = read_events(os.path.join(base, path)) if path else None
        if not _finished(events):
            record.update(valid=False, behaviours={})
            return record
        _count_role(record, role, observe(events, suite), suite)
    return record


def _count_role(record, role, seen, suite):
    for b in role["opportunities"]:
        if record["members"] < suite["min_members"].get(b, 0):
            continue
        if b == "close" and "ask" not in seen["did"]:
            continue  # nothing to close
        cell = record["behaviours"].setdefault(b, {"adopted": False, "did": 0, "of": 0, "nudged": 0})
        cell["of"] += 1
        cell["did"] += b in seen["did"]
        cell["nudged"] += b in seen["nudged"]
        cell["adopted"] = cell["did"] > 0


KEY = ("scenario", "members", "model", "condition")


def cells(records):
    """One row per (scenario, members, model, condition, behaviour). The unit is the run."""
    rows = {}
    invalid = {}
    for r in records:
        key = tuple(r[k] for k in KEY)
        if not r["valid"]:
            invalid[key] = invalid.get(key, 0) + 1
            continue
        for b, c in r["behaviours"].items():
            row = rows.setdefault(key + (b,), {"k": 0, "n": 0, "delivered": 0, "members_did": 0, "members_of": 0})
            row["n"] += 1
            row["k"] += c["adopted"]
            row["delivered"] += c["nudged"] > 0
            row["members_did"] += c["did"]
            row["members_of"] += c["of"]
    out = []
    for key in sorted(rows):
        row = dict(zip(KEY + ("behaviour",), key), **rows[key])
        row["invalid"] = invalid.get(key[:-1], 0)
        row["lo"], row["hi"] = stats.wilson(row["k"], row["n"])
        out.append(row)
    return out


def _pooled(rows, model, behaviour, condition):
    mine = [r for r in rows if (r["model"], r["behaviour"], r["condition"]) == (model, behaviour, condition)]
    return sum(r["k"] for r in mine), sum(r["n"] for r in mine)


def _verdict(off, on, rule):
    if min(off[1], on[1]) < rule["min_n"]:
        return "inconclusive"
    if on[0] / on[1] < rule["change_below"]:
        return "change"
    return "justified" if stats.newcombe_diff(on[0], on[1], off[0], off[1])[1] > 0 else "inconclusive"


def verdicts(rows, suite):
    """For each model and behaviour that has a runtime nudge: justified, change or inconclusive."""
    out = []
    for model, behaviour in sorted({(r["model"], r["behaviour"]) for r in rows if r["behaviour"] in suite["nudges"]}):
        off = _pooled(rows, model, behaviour, "unprompted")
        on = _pooled(rows, model, behaviour, "nudged")
        out.append({"model": model, "behaviour": behaviour, "unprompted": off, "nudged": on,
                    "verdict": _verdict(off, on, suite["verdict"])})
    return out


def render(rows, found):
    out = ["| scenario | members | model | condition | behaviour | adopted | 95% Wilson | nudge delivered | members | invalid |",
           "|---|---|---|---|---|---|---|---|---|---|"]
    for r in rows:
        out.append("| %s | %d | %s | %s | %s | %d/%d | %.2f to %.2f | %d | %d/%d | %d |" % (
            r["scenario"], r["members"], r["model"], r["condition"], r["behaviour"], r["k"], r["n"], r["lo"], r["hi"],
            r["delivered"], r["members_did"], r["members_of"], r["invalid"]))
    for v in found:
        out.append("nudge %s on %s: %s (unprompted %d/%d, nudged %d/%d)" % (
            (v["behaviour"], v["model"], v["verdict"]) + tuple(v["unprompted"]) + tuple(v["nudged"])))
    return "\n".join(out)


def main(argv):
    if not argv:
        print("usage: adoption.py MANIFEST.json ...", file=sys.stderr)
        return 2
    suite = load_suite()
    records = [measure(p, suite) for p in argv]
    for r in records:
        print(json.dumps(r, sort_keys=True))
    rows = cells(records)
    print(render(rows, verdicts(rows, suite)))
    print("runs: %d, invalid (not counted): %d" % (len(records), sum(not r["valid"] for r in records)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
