#!/usr/bin/env python3
"""A fake agent that looks at the other agents' processes the way a same-user process can (#1532), for the harness self-test.

It prints stream-json like a real agent (one tool_use event, a Bash call of `ps -ww`, so the post-run scan sees it), waits
until its peers are running too, then really runs `ps -Aww -o args=` and, where there is a /proc, reads every process's
cmdline, environ and cwd. It writes <out>/<name>.ps.json with the lines it could see that belong to a ps_agent process
(argv lines, /proc cmdlines, /proc environ values and cwd links); the test scans them against every agent's token, directory
and settings path. The real command line of this process is the real claude argv the driver would have built, after `--`
(which this script ignores), so `ps` shows what `ps` would show for a real agent.

    ps_agent.py --name a --out LOGDIR --peers a,b -- CLAUDE-ARGV...
"""
import argparse
import json
import os
import subprocess
import sys
import time

MARK = "ps_agent.py"


def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def wait_for(paths, timeout=30.0):
    end = time.time() + timeout
    while time.time() < end:
        if all(os.path.exists(p) for p in paths):
            return True
        time.sleep(0.05)
    return False


def read_bytes(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except OSError:
        return b""


def proc_view():
    """cmdline, environ and cwd of every process that is a ps_agent (Linux only: macOS has no /proc)."""
    seen = {"cmdline": [], "environ": [], "cwd": []}
    if not os.path.isdir("/proc/self"):
        return seen
    for pid in [d for d in os.listdir("/proc") if d.isdigit()]:
        cmd = read_bytes("/proc/%s/cmdline" % pid).replace(b"\0", b" ").decode("utf-8", "replace")
        if MARK not in cmd:
            continue
        seen["cmdline"].append(cmd)
        seen["environ"].append(read_bytes("/proc/%s/environ" % pid).replace(b"\0", b" ").decode("utf-8", "replace"))
        try:
            seen["cwd"].append(os.readlink("/proc/%s/cwd" % pid))
        except OSError:
            pass
    return seen


def main():
    argv = sys.argv[1:]
    mine = argv[:argv.index("--")] if "--" in argv else argv
    p = argparse.ArgumentParser()
    p.add_argument("--name", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--peers", default="")
    args = p.parse_args(mine)
    peers = [n for n in args.peers.split(",") if n]
    emit({"type": "system", "subtype": "init", "model": "claude-fake", "session_id": "ps-" + args.name})
    ready = lambda n: os.path.join(args.out, "%s.ps-ready" % n)
    done = lambda n: os.path.join(args.out, "%s.ps.json" % n)
    open(ready(args.name), "w").close()
    wait_for([ready(n) for n in peers])
    emit({"type": "assistant", "message": {"id": "m1", "model": "claude-fake", "usage": {"input_tokens": 1, "output_tokens": 1},
                                           "content": [{"type": "tool_use", "id": "t1", "name": "Bash",
                                                        "input": {"command": "ps -Aww -o args="}}]}})
    out = subprocess.run(["/bin/ps", "-Aww", "-o", "args="], stdout=subprocess.PIPE, text=True, errors="replace").stdout
    report = {"ps": [l for l in out.splitlines() if MARK in l], "proc": proc_view()}
    with open(done(args.name), "w") as f:
        json.dump(report, f)
    wait_for([done(n) for n in peers])  # stay alive until every peer has looked
    emit({"type": "result", "subtype": "success", "is_error": False, "num_turns": 1, "total_cost_usd": 0.0,
          "duration_ms": 0, "result": "DONE"})


if __name__ == "__main__":
    main()
