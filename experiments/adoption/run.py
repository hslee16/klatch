#!/usr/bin/env python3
"""Run one cell of the adoption suite (#1376) once: 2, 3 or 5 `claude -p` sessions with the role prompts of
scenarios/<name>.json, then the metric of adoption.py. The owner signed off the design on 2026-12-17; no budget is set. A real run costs money,
so nothing is run unless --claude and --session-budget-usd are both given, and neither has a default.

    python3 -I experiments/adoption/run.py --scenario slugify --members 3 --model haiku --condition unprompted \\
        --binary ARMS/unprompted/klatch --claude "$(command -v claude)" --session-budget-usd 0.5 --out RUNS

ARMS comes from build_arms.py. Every run gets its own store and project directory under a temp directory (removed
afterwards) and keeps its streams, stderr, histories, files and manifest.json in RUNS/<run>/. The last line of stdout is
the run's record, in the form experiments/variance/repeat.py reads. Exit 0 for a valid run, 1 for an invalid one (kept),
2 when the run is refused before any session starts.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.append(HERE)
sys.path.append(os.path.dirname(HERE))
sys.path.append(os.path.join(os.path.dirname(HERE), "variance"))
import adoption  # noqa: E402
import orphan_guard  # noqa: E402
import repeat  # noqa: E402

# what would tie a session to this machine's klatch or to the agent session that started the runner
SCRUBBED = ("KLATCH_", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_AGENT_ID", "CLAUDECODE")


class Refused(Exception):
    pass


def load_scenario(name):
    with open(os.path.join(HERE, "scenarios", name + ".json")) as f:
        return json.load(f)


def prompt(scenario, role, klatch, private):
    text = scenario["roles"][role]["prompt"] + " " + scenario["common"]
    return text.replace("{klatch}", klatch).replace("{private}", private)


def _sha(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def check_arm(binary, condition):
    """The arm.json beside the binary (build_arms.py) must name this condition and these bytes."""
    label = os.path.join(os.path.dirname(os.path.abspath(binary)), "arm.json")
    try:
        with open(label) as f:
            arm = json.load(f)
    except (OSError, ValueError):
        raise Refused("no readable arm.json beside the binary; build the arms with build_arms.py")
    if arm.get("condition") != condition or arm.get("sha256") != _sha(binary):
        raise Refused("arm.json does not say that this binary is the %s arm" % condition)


def check(args, suite):
    if args.scenario not in suite["scenarios"]:
        raise Refused("scenario %r is not registered in suite.json" % args.scenario)
    if args.members not in suite["members"]:
        raise Refused("members %d is not registered in suite.json" % args.members)
    if args.model not in suite["models"]:
        raise Refused("model %r is not one of the suite's (opus is deferred, owner 2026-12-05)" % args.model)
    if args.condition not in suite["conditions"]:
        raise Refused("condition %r is not registered in suite.json" % args.condition)
    if not os.path.basename(args.binary).startswith("klatch"):
        raise Refused("the binary's name must start with klatch, or the metric sees none of its calls")
    if not (os.path.isfile(args.binary) and os.access(args.binary, os.X_OK)):
        raise Refused("%s is not executable" % args.binary)
    check_arm(args.binary, args.condition)


def write_files(root, files):
    for rel, content in files.items():
        if content.startswith("@"):
            with open(os.path.join(HERE, content[1:])) as f:
                content = f.read()
        path = os.path.join(root, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(content)


class Cell:
    def __init__(self, args, scenario, work, out):
        self.args, self.scenario, self.work, self.out = args, scenario, work, out
        self.klatch = os.path.abspath(args.binary)
        self.project = os.path.join(work, "proj")
        self.sessions = {}
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(SCRUBBED)}
        self.env.update(KLATCH_HOME=os.path.join(work, "home"), KLATCH_KEY_DIR=os.path.join(work, "keys"),
                        KLATCH_BIN=self.klatch)
        for d in (self.project, self.env["KLATCH_HOME"], self.env["KLATCH_KEY_DIR"]):
            os.makedirs(d, mode=0o700)

    def klatch_as(self, name, *argv):
        return subprocess.run([self.klatch] + list(argv), cwd=self.project, env=dict(self.env, KLATCH_NAME=name),
                              stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=60)

    def prepare(self):
        write_files(self.project, self.scenario["files"])
        if self.klatch_as("observer", "init", "--scope", "project", "--yes").returncode != 0:
            raise Refused("klatch init failed")
        # a third name in the lobby, as in dm-adoption: klatch prints no dm move line in a room of two members
        self.klatch_as("observer", "join", "lobby")

    def command(self, name, private):
        a = self.args
        cmd = [a.claude, "-p", prompt(self.scenario, name, self.klatch, private), "--model", a.model,
               "--setting-sources", "local", "--strict-mcp-config", "--disable-slash-commands",
               "--no-session-persistence", "--permission-mode", "acceptEdits", "--allowedTools",
               "Bash(%s:*)" % self.klatch, "Read", "Edit", "Write", "Glob", "Grep",
               "--max-budget-usd", str(a.session_budget_usd),
               "--output-format", "stream-json", "--verbose", "--include-hook-events"]
        return cmd + (["--add-dir", private] if self.scenario["roles"][name].get("private") else [])

    def start(self, name):
        private = os.path.join(self.work, "private", name)
        write_files(private, self.scenario["roles"][name].get("private", {}))
        with open(os.path.join(self.out, name + ".stream.jsonl"), "w") as out, \
                open(os.path.join(self.out, name + ".err"), "w") as err:
            p = subprocess.Popen(self.command(name, private), cwd=self.project, env=dict(self.env, KLATCH_NAME=name),
                                 stdin=subprocess.DEVNULL, stdout=out, stderr=err, start_new_session=True)
        self.sessions[name] = (p, time.monotonic() + self.args.session_timeout)
        orphan_guard.guard(-p.pid, self.args.session_timeout + 60)

    def wait_for_first_post(self, name, limit):
        """Until the first member's message exists, it ended, or the bound: the others then find something to answer."""
        posted = re.compile(r"^\[\d+ \d+ %s[ \]]" % re.escape(name), re.M)
        p, deadline = self.sessions[name]
        end = min(deadline, time.monotonic() + limit)
        while time.monotonic() < end and p.poll() is None:
            if posted.search(self.klatch_as(name, "history", "--last", "20").stdout):
                return
            time.sleep(0.2)

    def finish(self):
        """Wait for every session, then kill its whole process group: a background wait must not outlive it."""
        for p, deadline in self.sessions.values():
            try:
                p.wait(timeout=max(0.0, deadline - time.monotonic()))
            except subprocess.TimeoutExpired:
                pass
            self.kill(p)

    def kill(self, p):
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
        p.wait()

    def keep(self, names):
        """What the streams do not hold: each member's view of the rooms and the files it left."""
        for name in names:
            with open(os.path.join(self.out, "history-%s.txt" % name), "w") as f:
                f.write(self.klatch_as(name, "history").stdout)
        shutil.copytree(self.project, os.path.join(self.out, "files"), ignore=shutil.ignore_patterns(".claude"))


def agent_numbers(stream):
    results = [e for e in adoption.read_events(stream) or [] if e.get("type") == "result"]
    if not results:
        return {"outcome": "no-result"}
    return repeat.normalise_claude(results[-1])["agent"]


def manifest(args, run_id, names, out):
    m = {"run": run_id, "scenario": args.scenario, "members": args.members, "model": args.model,
         "condition": args.condition, "streams": {n: n + ".stream.jsonl" for n in names},
         "binary": os.path.abspath(args.binary), "binary_sha256": _sha(args.binary),
         "scenario_sha256": _sha(os.path.join(HERE, "scenarios", args.scenario + ".json")),
         "session_budget_usd": args.session_budget_usd, "suite_status": adoption.load_suite()["status"]}
    path = os.path.join(out, "manifest.json")
    with open(path, "w") as f:
        json.dump(m, f, indent=2, sort_keys=True)
    return path


def run_cell(args):
    suite = adoption.load_suite()
    check(args, suite)
    scenario = load_scenario(args.scenario)
    names = [r["name"] for r in suite["scenarios"][args.scenario]["roles"][:args.members]]
    run_id = "%s-%d-%s-%s-%s-%d" % (args.scenario, args.members, args.model, args.condition,
                                    time.strftime("%Y%m%dT%H%M%SZ", time.gmtime()), os.getpid())
    out = os.path.join(os.path.abspath(args.out), run_id)
    with tempfile.TemporaryDirectory(prefix="klatch-adopt.", ignore_cleanup_errors=True) as work:
        cell = Cell(args, scenario, os.path.realpath(work), out)
        os.makedirs(out)
        try:
            cell.prepare()
            path = manifest(args, run_id, names, out)
            cell.start(names[0])
            cell.wait_for_first_post(names[0], args.start_wait)
            for name in names[1:]:
                cell.start(name)
            cell.finish()
            cell.keep(names)
        finally:
            for p, _ in cell.sessions.values():
                cell.kill(p)
    record = adoption.measure(path, suite)
    record["manifest"] = path
    record["agents"] = {n: agent_numbers(os.path.join(out, n + ".stream.jsonl")) for n in names}
    return record


def parse(argv):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    for flag in ("--scenario", "--model", "--condition", "--binary", "--claude", "--out"):
        ap.add_argument(flag, required=True)
    ap.add_argument("--members", type=int, required=True)
    ap.add_argument("--session-budget-usd", type=float, required=True)
    ap.add_argument("--session-timeout", type=float, default=600, help="seconds before a session is killed")
    ap.add_argument("--start-wait", type=float, default=120, help="longest wait for the first member's message")
    return ap.parse_args(argv)


def _terminated(signum, frame):
    sys.exit(128 + signum)  # unwinds, so the sessions are killed and the store removed


def main(argv):
    args = parse(argv)
    signal.signal(signal.SIGTERM, _terminated)
    try:
        record = run_cell(args)
    except Refused as e:
        print("run.py: %s" % e, file=sys.stderr)
        return 2
    print(json.dumps(record, sort_keys=True))
    return 0 if record["valid"] else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
