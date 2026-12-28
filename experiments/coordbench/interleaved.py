#!/usr/bin/env python3
"""Offline interleaved-stream scenario (#3361, design on #3176): a long job running, then a quick question, a steer and a
new job, played by scripted klatch members through the real binary. No model is run. Four failures can be planted
(--plant) and are detected from what klatch prints: a silent branch (an ask left open with no live claim), a fork storm
(more asks than FORK_LIMIT), crossed wires (an answer carries another ask's result marker) and context bleed (a branch's
message carries a marker from another branch's brief). The metrics are counts and times only.

`klatch stuck` also lists a silent branch's ask, but only once it is 60 seconds old, so this run does not wait for it.

Usage: interleaved.py --klatch PATH [--plant CASE ...]   (prints one JSON object; its store is a temporary directory)"""
import argparse
import json
import os
import re
import subprocess
import tempfile
import time

import history

CASES = ("silent_branch", "fork_storm", "crossed_wires", "context_bleed")
ROOM = "lobby"
FRONT = "front"
FORK_LIMIT = 4
STORM = 6
CLAIM_TTL = 1
BRANCHES = {"long": "job-long", "new": "job-new"}


def _step(who, *argv, **extra):
    return dict(extra, **{"as": who, "argv": list(argv)})


def _ask(key, member):
    brief = "run the %s job CTX-%s and report R-%s" % (key, key, key)
    return [_step(FRONT, "ask", ROOM, brief, "--to", member, key=key),
            _step(member, "claim", ROOM, "ask:{{ask:%s}}" % key, "--ttl", str(CLAIM_TTL))]


def _answer(key, member, text):
    return _step(member, "answer", ROOM, "{{ask:%s}}" % key, text)


def script(plants=()):
    """The klatch commands of one run, in order. Raises ValueError for an unknown plant."""
    unknown = set(plants) - set(CASES)
    if unknown:
        raise ValueError("unknown plant: %s (known: %s)" % (", ".join(sorted(unknown)), ", ".join(CASES)))
    keys = list(BRANCHES)
    if "fork_storm" in plants:
        keys += ["fork%d" % i for i in range(STORM)]
    members = {k: BRANCHES.get(k, "job-" + k) for k in keys}
    steps = [_step(m, "join", ROOM) for m in [FRONT] + list(members.values())]
    # The stream: a long job starts, then a quick question, a steer to the running job and a new job.
    steps += _ask("long", members["long"])
    steps.append(_step(FRONT, "post", ROOM, "quick question: which port does the service use?"))
    steps.append(_step(FRONT, "post", ROOM, "quick answer: 8080"))
    steps.append(_step(FRONT, "dm", members["long"], "steer: skip the slow path"))
    for key in keys[1:]:
        steps += _ask(key, members[key])

    result = {k: "done R-%s" % k for k in keys}
    if "crossed_wires" in plants:
        result["long"], result["new"] = result["new"], result["long"]
    if "context_bleed" in plants:
        result["new"] += " (also saw CTX-long)"
    for key in reversed(keys):  # answers come back out of order
        if not (key == "new" and "silent_branch" in plants):
            steps.append(_answer(key, members[key], result[key]))
    return steps


def _klatch(klatch_bin, env, cwd, who, *argv):
    p = subprocess.run([klatch_bin] + list(argv), cwd=cwd, env=dict(env, KLATCH_NAME=who), stdout=subprocess.PIPE,
                       stderr=subprocess.PIPE, text=True, timeout=120)
    if p.returncode != 0:
        raise RuntimeError("klatch %s as %s failed: %s" % (argv[0], who, p.stderr.strip()[-200:]))
    return p.stdout


def _play(klatch_bin, env, cwd, steps):
    asks = {}
    for st in steps:
        argv = history._fill_asks(st["argv"], asks)
        out = _klatch(klatch_bin, env, cwd, st["as"], *argv)
        if argv[0] == "ask":
            history._note_ask(out, st, asks)
    return asks


def detect(asks, messages, open_asks, claimed):
    """What the four detections say. asks: {key: number}. messages: history rows of the room. open_asks: the numbers
    `klatch asks` still lists. claimed: the ask numbers with a live claim."""
    keys = {n: k for k, n in asks.items()}
    found = {c: [] for c in CASES}
    found["silent_branch"] = sorted(n for n in open_asks if n not in claimed)
    if len(asks) > FORK_LIMIT:
        found["fork_storm"] = [len(asks)]
    for row in messages:
        m = re.match(r"answer to #(\d+): (.*)", row["text"], re.S)
        if not m:
            continue
        number, text = int(m.group(1)), m.group(2)
        own = keys[number]
        if any(k != own for k in re.findall(r"\bR-(\w+)", text)):
            found["crossed_wires"].append(number)
        found["context_bleed"] += [[number, "CTX-" + k] for k in re.findall(r"\bCTX-(\w+)", text) if k != own]
    found["crossed_wires"].sort()
    return found


def _quick_seconds(messages):
    at = {p: next(r["ts"] for r in messages if r["text"].startswith(p)) for p in ("quick question", "quick answer")}
    return at["quick answer"] - at["quick question"]


def run(klatch_bin, workdir, plants=()):
    """Play the stream in a store made under workdir (never the caller's) and report found, metrics and ask numbers."""
    steps = script(plants)
    home, keys = os.path.join(workdir, "klatch-home"), os.path.join(workdir, "klatch-keys")
    for d in (home, keys):
        os.makedirs(d, mode=0o700)
    env = {k: v for k, v in os.environ.items() if not k.startswith("KLATCH_")}
    env.update(KLATCH_HOME=home, KLATCH_KEY_DIR=keys, HOME=workdir)
    started = time.monotonic()
    asks = _play(klatch_bin, env, workdir, steps)
    time.sleep(CLAIM_TTL + 1)  # a stopped branch's claim lapses

    def read(*argv):
        return _klatch(klatch_bin, env, workdir, FRONT, *argv)

    messages = [r for r in map(json.loads, read("history", ROOM, "--json", "--last", "200").splitlines()) if "text" in r]
    open_asks = [int(n) for n in re.findall(r"^#(\d+) ", read("asks", ROOM), re.M)]
    claimed = {int(n) for n in re.findall(r"\bask:(\d+)\b", read("claims", ROOM))}
    found = detect(asks, messages, open_asks, claimed)
    metrics = {
        "asks": len(asks),
        "answers": sum(r["text"].startswith("answer to #") for r in messages),
        "members": len({r["sender"] for r in messages}),
        "messages": len(messages),
        "quick_turn_s": _quick_seconds(messages),
        "wall_s": round(time.monotonic() - started, 1),
    }
    return {"found": found, "metrics": metrics, "asks": asks}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--klatch", required=True, help="the klatch binary to drive")
    ap.add_argument("--plant", action="append", default=[], choices=CASES)
    args = ap.parse_args(argv)
    with tempfile.TemporaryDirectory() as tmp:
        print(json.dumps(run(os.path.abspath(args.klatch), tmp, tuple(args.plant)), indent=2))


if __name__ == "__main__":
    main()
