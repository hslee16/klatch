#!/usr/bin/env python3
"""Records trace.json from a REAL run: python3 design/figures/live.py path/to/klatch

Four Claude agents (`claude -p`, the signed-in account) build a small made-up Python tool together and coordinate
through a throwaway klatch store. It uses model quota. Each agent's `klatch` is a shim that notes claims, releases and
refusals; posts and direct messages come from `klatch history`. Only names, kinds, times and claimed paths are written;
no message text. Hooks, MCP servers and your own klatch store are kept out of the run. macOS only (sandbox-exec)."""
import json, os, pathlib, re, shutil, subprocess, sys, tempfile, time

import record
from record import AGENTS

MODEL = "sonnet"
PARTS = {
    "ada": "tasklog/parser.py: turn one line of input text into a task",
    "brio": "tasklog/store.py: save and load the tasks as a file",
    "cleo": "tasklog/cli.py: the add, list and done commands, using the parser and the store",
    "dune": "tests/ and README.md: tests for all three modules and short usage notes",
}
PROMPT = """You are {who}, one of four agents building a tiny Python task logger in this directory. Read SPEC.md first.
Your part: {part}. The others: {others}.

You work at the same time in the same files, so coordinate through klatch. Your klatch command is {klatch}
(always call it by that full path, one command per call):
  {klatch} claim lobby <path>       before you edit a file; a refusal means another agent holds it
  {klatch} release lobby <path>     as soon as you are done with it
  {klatch} ask lobby "interface: <question>"     when you need something from another part
  {klatch} answer lobby <number> "<answer>"      for an open ask about your part
  {klatch} dm <name> "<text>"       for one agent only
  {klatch} fact lobby --how "<how you know>" "<what>"     something you checked
  {klatch} post lobby "<text>"      status for everyone
  {klatch} wait lobby --timeout 45  to wait for news; it prints new messages
tasklog/models.py is shared: whoever needs a field in it edits it. Check for asks about your part before you finish.
Keep the code small. Finish by posting "done: <your part>"."""
SPEC = """# tasklog

A command line task logger: `python3 -m tasklog.cli add|list|done`.

An input line such as "buy milk #home !2" is a task with a title, tags and a priority.
The interfaces between the modules are not fixed here: agree them with each other.
"""
VALUED = {"--ttl", "--reason", "--anchor", "--how", "--timeout", "--as-member", "--member-scope", "--member-kind"}


def shim(root, who, args):
    """Runs the real binary for one agent and notes what happened to claims."""
    cfg = json.loads((root / "cfg.json").read_text())
    done = subprocess.run([cfg["bin"], *args], env=agent_env(root, who), capture_output=True, text=True)
    sys.stdout.write(done.stdout)
    sys.stderr.write(done.stderr)
    words, skip = [], False
    for a in args:
        if not skip and not a.startswith("-"):
            words.append(a)
        skip = a in VALUED
    if len(words) >= 3 and words[0] in ("claim", "release") and not words[2].startswith("ask:"):
        verb, what = words[0], words[2].removeprefix(str(root / "work") + "/").removeprefix("./")
        event = {"t": time.time(), "who": who, "what": what}
        if done.returncode == 0:
            event["kind"] = verb
            if ttl := re.search(r" for (\d+)s", done.stdout):
                event["ttl"] = int(ttl[1])
        elif verb == "claim" and "refused:" in done.stderr:
            event["kind"] = "refused"
        if "kind" in event:
            with open(root / "claims.log", "a") as log:
                log.write(json.dumps(event) + "\n")
    return done.returncode


def agent_env(root, who):
    return {"PATH": "/usr/bin:/bin", "HOME": str(root / "home"), "KLATCH_HOME": str(root / "home/k"),
            "KLATCH_KEY_DIR": str(root / "keys"), "KLATCH_NAME": who}


def run_agents(root, binary):
    home, work = os.environ["HOME"], root / "work"
    for d in ("keys", "home", "work/tasklog", "work/tests"):
        (root / d).mkdir(parents=True, mode=0o700, exist_ok=True)
    (work / "SPEC.md").write_text(SPEC)
    (work / "tasklog/models.py").write_text('"""Shared types."""\n')
    (work / "tasklog/__init__.py").write_text("")
    (root / "cfg.json").write_text(json.dumps({"bin": binary}))
    secret = " ".join(f'(subpath "{home}/{d}")' for d in (".klatch", ".klatch-governingdocs", ".ssh", ".codex", ".omp", ".pi"))
    (root / "box.sb").write_text(f"""(version 1)
(allow default)
(deny file-write* (subpath "{home}"))
(allow file-write* (subpath "{home}/.claude") (regex #"^{home}/\\.claude\\.json") (subpath "{home}/Library/Caches") (subpath "{home}/Library/Keychains"))
(deny file-read* file-write* {secret})
""")

    def run(who, *args):
        return subprocess.run([binary, *args], env=agent_env(root, who), capture_output=True, text=True, timeout=60)

    for who in AGENTS:
        run(who, "join", "lobby").check_returncode()
    claude, t0, procs = shutil.which("claude"), time.time(), {}
    for who in AGENTS:
        klatch = root / f"bin-{who}" / "klatch"
        klatch.parent.mkdir()
        klatch.write_text(f'#!/bin/sh\nPYTHONDONTWRITEBYTECODE=1 exec /usr/bin/python3 "{pathlib.Path(__file__).resolve()}" --shim "{root}" {who} "$@"\n')
        klatch.chmod(0o755)
        others = "; ".join(f"{n} has {p.split(':')[0]}" for n, p in PARTS.items() if n != who)
        prompt = PROMPT.format(who=who, part=PARTS[who], others=others, klatch=klatch)
        env = {**agent_env(root, who), "HOME": home, "USER": os.environ["USER"], "SHELL": "/bin/bash",
               "PATH": f"{klatch.parent}:/usr/bin:/bin"}
        argv = ["sandbox-exec", "-f", str(root / "box.sb"), claude, "-p", "--safe-mode", "--model", MODEL,
                "--no-session-persistence", "--tools", "Bash,Read,Edit,Write", "--permission-mode", "dontAsk",
                "--allowedTools", f"Read,Edit,Write,Bash({klatch} *),Bash(python3 *),Bash(ls *)", "--output-format", "json"]
        proc = subprocess.Popen(argv, cwd=work, env=env, stdin=subprocess.PIPE, stdout=open(root / f"{who}.json", "w"),
                                stderr=subprocess.STDOUT, text=True, start_new_session=True)
        proc.stdin.write(prompt)
        proc.stdin.close()
        procs[who] = proc
    try:
        for who, proc in procs.items():
            proc.wait(timeout=max(1, t0 + 900 - time.time()))
    finally:
        for proc in procs.values():
            if proc.poll() is None:
                os.killpg(proc.pid, 9)
    return run, t0, {who: p.returncode for who, p in procs.items()}


def main(argv):
    if argv[:1] == ["--shim"]:
        return shim(pathlib.Path(argv[1]), argv[2], argv[3:])
    binary = shutil.which(argv[0] if argv else "klatch")
    if not binary:
        sys.exit("no klatch binary found: pass its path as the first argument")
    # kept afterwards so the run can be checked; remove it when done
    root = pathlib.Path(tempfile.mkdtemp(prefix="klatch-live-")).resolve()
    print(f"run directory: {root}", flush=True)
    run, t0, codes = run_agents(root, binary)
    print("exit codes:", codes)
    events = record.messages(run, t0)
    log = root / "claims.log"
    for line in log.read_text().splitlines() if log.exists() else []:
        event = json.loads(line)
        events.append({**event, "t": round(event["t"] - t0, 2)})
    version = run(AGENTS[0], "--version").stdout.split()[1]
    if any(codes.values()):
        sys.exit("an agent did not finish: trace.json left as it was")
    record.write(f"live run: four Claude agents ({MODEL}), real klatch binary ({{version}}), throwaway store, made-up task", version, events)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
