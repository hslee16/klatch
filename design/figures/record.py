#!/usr/bin/env python3
"""Records trace.json, the scripted data behind the run figure: python3 design/figures/record.py [path/to/klatch]

Four SCRIPTED agents drive a real klatch binary (default: `klatch` on PATH) in a throwaway store on a made-up task.
No model runs. What the agents do and the pauses between commands are made up, so a new recording differs in timing.
Only names, kinds, times and claimed paths are written; no message text. Messages come from `klatch history`;
claims, releases and refusals come from the commands' exit status."""
import itertools, json, pathlib, re, shutil, subprocess, sys, tempfile, time

AGENTS = ("ada", "brio", "cleo", "dune")

# (pause in seconds, who, verb, arguments). ASK1 and ASK2 stand for the numbers of the first and second ask.
SCRIPT = [
    (1.5, "ada", "post", "lobby", "plan: parser, store, cli, docs"),
    (1.5, "ada", "claim", "lobby", "src/parser"),
    (1.0, "brio", "claim", "lobby", "src/store"),
    (1.5, "cleo", "claim", "lobby", "src/parser"),  # refused: ada holds it
    (1.0, "cleo", "claim", "lobby", "docs"),
    (1.5, "dune", "claim", "lobby", "tests"),
    (2.5, "cleo", "dm", "ada", "is the token format settled?"),
    (2.0, "ada", "dm", "cleo", "yes, see the parser header"),
    (2.0, "brio", "ask", "lobby", "interface: what does parse() return on an empty file?"),
    (3.0, "dune", "fact", "lobby", "--how", "ran the empty-file test", "parse returns an empty list"),
    (1.5, "ada", "answer", "lobby", "ASK1", "an empty list"),
    (2.5, "ada", "release", "lobby", "src/parser"),
    (1.5, "cleo", "claim", "lobby", "src/parser"),  # now granted
    (2.0, "brio", "dm", "dune", "store fixtures are ready"),
    (2.5, "dune", "ask", "lobby", "review: tests for the store"),
    (2.0, "cleo", "release", "lobby", "src/parser"),
    (1.5, "brio", "answer", "lobby", "ASK2", "looks right"),
    (2.0, "ada", "claim", "lobby", "src/cli"),
    (2.5, "brio", "release", "lobby", "src/store"),
    (1.0, "brio", "post", "lobby", "store done"),
    (2.0, "dune", "claim", "lobby", "src/store"),
    (3.0, "cleo", "fact", "lobby", "--how", "built the docs", "the example in the guide runs"),
    (2.0, "cleo", "release", "lobby", "docs"),
    (2.0, "dune", "release", "lobby", "src/store"),
    (1.0, "dune", "release", "lobby", "tests"),
    (2.0, "ada", "release", "lobby", "src/cli"),
    (1.5, "ada", "post", "lobby", "all four parts in"),
]


def messages(run, t0):
    """The room's posts and every direct message, as events without their text."""
    events = []
    rooms = [(AGENTS[0], "lobby")] + [(a, f"dm.{a}.{b}") for a, b in itertools.combinations(sorted(AGENTS), 2)]
    for who, room in rooms:
        for line in run(who, "history", room, "--json", "--last", "200").stdout.splitlines():
            if not line.startswith("{") or '"seq"' not in line:
                continue
            m = json.loads(line)
            text, event = m["text"], {"t": max(0, round(m["ts"] - t0, 2)), "who": m["sender"], "seq": m["seq"]}
            if room.startswith("dm."):
                event.update(kind="dm", to=next(n for n in room.split(".")[1:] if n != m["sender"]))
            elif text.startswith("seeking:"):
                event.update(kind="ask")
            elif answer := re.match(r"answer to #(\d+)", text):
                event.update(kind="answer", ref=int(answer[1]))
            else:
                event.update(kind="fact" if text.startswith("fact:") else "post")
            events.append(event)
    return events


def write(source, version, events):
    out = pathlib.Path(__file__).with_name("trace.json")
    events = sorted(events, key=lambda e: e["t"])
    trace = {"source": source.format(version=version), "agents": list(AGENTS),
             "end": round(events[-1]["t"] + 2, 2), "events": events}
    out.write_text(json.dumps(trace, indent=1) + "\n")
    print(f"wrote {out.name}: {len(events)} events. Now run: node design/figures/build.mjs")


def record(root):
    (root / "keys").mkdir(mode=0o700)
    (root / "home").mkdir()

    def run(who, *args):  # a clean environment: nothing of this machine's klatch, harness or keychain settings
        env = {"PATH": "/usr/bin:/bin", "HOME": str(root / "home"), "KLATCH_HOME": str(root / "home/k"),
               "KLATCH_KEY_DIR": str(root / "keys"), "KLATCH_NAME": who}
        return subprocess.run([BIN, *args], env=env, capture_output=True, text=True, timeout=60)

    t0, events, asks = time.time(), [], []
    for who in AGENTS:
        time.sleep(0.4)
        run(who, "join", "lobby").check_returncode()
    for pause, who, verb, *args in SCRIPT:
        time.sleep(pause)
        args = [asks[int(a[3:]) - 1] if re.fullmatch(r"ASK\d", a) else a for a in args]
        done = run(who, verb, *args)
        if verb in ("claim", "release"):
            kind = verb if done.returncode == 0 else "refused"
            events.append({"t": round(time.time() - t0, 2), "who": who, "kind": kind, "what": args[1]})
        else:
            done.check_returncode()
        if verb == "ask":
            asks.append(re.search(r"#(\d+)", done.stdout)[1])

    events += messages(run, t0)
    version = run(AGENTS[0], "--version").stdout.split()[1]
    return version, events


if __name__ == "__main__":
    BIN = shutil.which(sys.argv[1] if len(sys.argv) > 1 else "klatch")
    if not BIN:
        sys.exit("no klatch binary found: pass its path as the first argument")
    with tempfile.TemporaryDirectory() as tmp:
        version, events = record(pathlib.Path(tmp))
    write("scripted agents, real klatch binary ({version}), throwaway store; behaviour and pacing made up", version, events)
