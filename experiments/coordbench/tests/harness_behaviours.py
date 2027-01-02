"""The behaviours every klatch harness adapter must have (#3100), written once. `BEHAVIOURS` is the list; each entry is a
check of one scripted session. An adapter is a function `run(Scenario) -> Session`. For a harness that reads a model file and
takes a command line, `scripted(launch)` builds that function: it runs the harness against the scripted fake model server
(#3075) with a fake `klatch` that logs its arguments, in a private HOME, with no model, key or network. `launch(base_url,
home, work)` writes the harness's model file and returns the command line. `Cases` turns the list into unittest tests."""
import collections
import json
import os
import signal
import stat
import subprocess
import sys
import tempfile
import time

from helpers import BENCH

SERVER = os.path.join(BENCH, "fake_model_server.py")
CONVENTION = "[klatch convention v2] You share the room with others. UNIQUE-CONVENTION-MARK"
MARK = "UNIQUE-CONVENTION-MARK"
PING = "PING-FROM-W2"
WROTE = "hello-from-fake-model"
SESSION_END = "session end --checkpoint"
LIMIT = 90

# `mail` is None, True (arrives while the first tool call runs) or "late" (waiting once the last request has been sent).
Scenario = collections.namedtuple("Scenario", "member klatch_down mail", defaults=(True, False, None))
# `requests` are the non-auxiliary model requests; `calls` the klatch command lines; `leftovers` the processes still alive
# after the harness exited; `wrote` what the scripted tool call left in out.txt.
Session = collections.namedtuple("Session", "returncode stderr requests calls leftovers wrote", defaults=(WROTE,))

FAKE_KLATCH = """#!/bin/sh
echo "$*" >> "$FAKE_KLATCH_LOG"
case "$1" in
  convention) case "$*" in *--team*) echo "[klatch team v1] UNIQUE-TEAM-MARK" ;; *) echo "%s" ;; esac ;;
  board) echo "claims:"; [ -n "$FAKE_GOAL" ] && printf 'goals:\\n  #1 ship it\\n' ;;
  claims) printf 'src/a.rs\tw1\t600s left\t\nsrc/b.rs\tw2\t600s left\t\n' ;;
  hook) case "$*" in *--owed*) [ -n "$FAKE_OWED" ] && echo "$FAKE_OWED"; exit 0 ;; esac
        in=$(cat)
        echo "$in" >> "$FAKE_KLATCH_LOG.stdin"
        case "$in" in *PreToolUse*)
          [ -n "$FAKE_HOOK_SLOW" ] && sleep 10
          [ -n "$FAKE_HOOK_FAIL" ] && exit 1
          case "$in" in *"$FAKE_BLOCK_PATH"*) [ -n "$FAKE_BLOCK_PATH" ] && { echo "klatch: $FAKE_BLOCK_PATH is claimed by w2 (editing the parser); ask w2 or pick another file" >&2; exit 2; } ;; esac
          exit 0 ;;
        esac
        ;;
  session) [ "$2" = prompt ] || exit 0
        if [ -n "$FAKE_MAIL" ] && [ -f "$FAKE_MAIL" ]; then cat "$FAKE_MAIL"; rm -f "$FAKE_MAIL"; fi
        if [ -n "$FAKE_MAIL_AFTER" ] && grep -q '"turn": 1,' "$FAKE_MAIL_AFTER" 2>/dev/null; then echo %s; fi ;;
esac
exit 0
""" % (CONVENTION, PING)


def write_fake_klatch(directory):
    path = os.path.join(directory, "fake-klatch")
    with open(path, "w") as f:
        f.write(FAKE_KLATCH)
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
    return path


def lines(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        return f.read().splitlines()


def _ran(t, s, note=""):
    """The harness finished the scripted session: the tool call ran and no request beyond the script was sent."""
    t.assertEqual(s.returncode, 0, note + s.stderr[-800:])
    t.assertEqual(s.wrote, WROTE, note)
    t.assertEqual([r["turn"] for r in s.requests], [0, 1], note)


def convention_once(t, run):
    s = run(Scenario())
    _ran(t, s)
    t.assertEqual(json.dumps(s.requests[0]["system"]).count(MARK), 1, str(s.requests[0]["system"])[:600])
    t.assertEqual(s.requests[1]["messages"][-1]["role"], "tool")
    t.assertTrue(any(c.startswith("join ") for c in s.calls), s.calls)


def inert_without_member(t, run):
    s = run(Scenario(member=False))
    _ran(t, s)
    t.assertEqual(s.calls, [])
    t.assertNotIn(MARK, json.dumps(s.requests))


def klatch_down(t, run):
    s = run(Scenario(klatch_down=True))
    _ran(t, s)
    t.assertNotIn(MARK, json.dumps(s.requests[0]["system"]))


def mail_reaches_next_request(t, run):
    s = run(Scenario(mail=True))
    _ran(t, s)
    t.assertNotIn(PING, json.dumps(s.requests[0]["messages"]))
    t.assertIn(PING, json.dumps(s.requests[1]["messages"]))


def nothing_after_last_turn(t, run):
    _ran(t, run(Scenario(mail="late")), "mail waiting after the last request: ")


def claims_released_at_exit(t, run):
    s = run(Scenario())
    _ran(t, s)
    t.assertIn(SESSION_END, s.calls)


def no_process_left(t, run):
    s = run(Scenario())
    _ran(t, s)
    t.assertEqual(s.leftovers, [])


BEHAVIOURS = tuple((f.__name__, f) for f in (
    convention_once, inert_without_member, klatch_down, mail_reaches_next_request, nothing_after_last_turn,
    claims_released_at_exit, no_process_left))


class Cases:
    """One test per behaviour. Mix into a unittest.TestCase that has `run_session(scenario)`."""


for _name, _check in BEHAVIOURS:
    setattr(Cases, "test_" + _name, lambda self, check=_check: check(self, self.run_session))


def _script(flag):
    command = "echo %s > out.txt" % WROTE + ("; echo %s > %s" % (PING, flag) if flag else "")
    return {"model": "fake-model", "aux": {"text": "ok"}, "default": [
        {"tool_calls": [{"name": "bash", "arguments": {"command": command}}]}, {"text": "done"}]}


def _working_in(directory):
    """Pids whose working directory is under the directory: a detached daemon may name it nowhere else (#3380)."""
    root = os.path.realpath(directory) + os.sep
    cwds = []
    if os.path.isdir("/proc/self"):
        for pid in os.listdir("/proc"):
            try:
                if pid.isdigit():
                    cwds.append((int(pid), os.readlink("/proc/%s/cwd" % pid)))
            except OSError:
                pass  # gone, or another user's
    else:
        out = subprocess.run(["lsof", "-w", "-a", "-d", "cwd", "-u", str(os.getuid()), "-Fn"], capture_output=True,
                             text=True, stdin=subprocess.DEVNULL).stdout  # exit 1 on some systems with full output
        pid = 0
        for line in out.splitlines():
            if line.startswith("p"):
                pid = int(line[1:])
            elif line.startswith("n"):
                cwds.append((pid, line[1:]))
    return {pid for pid, cwd in cwds if (cwd + os.sep).startswith(root)}


def _alive(group, directory, skip):
    """Processes of the harness's group, or naming or working in the session's directory, as "pid command" lines."""
    out = subprocess.run(["ps", "-A", "-o", "pid=,pgid=,command="], capture_output=True, text=True, errors="replace",
                         stdin=subprocess.DEVNULL, check=True).stdout
    found, working = [], _working_in(directory)
    for line in out.splitlines():
        pid, pgid, command = (line.split(None, 2) + [""])[:3]
        if int(pid) not in skip and (int(pgid) == group or directory in command or int(pid) in working):
            found.append("%s %s" % (pid, command))
    return found


def _kill(pid):
    try:
        os.kill(pid, signal.SIGKILL)
    except ProcessLookupError:
        pass


def scripted(launch, settle=10):
    """The adapter for a harness started from a command line. `settle` is how long a detached child may take to finish."""
    def run(scenario):
        with tempfile.TemporaryDirectory() as tmp:
            home, work = os.path.join(tmp, "home"), os.path.join(tmp, "work")
            os.makedirs(home)
            os.makedirs(work)
            paths = {n: os.path.join(tmp, n) for n in ("script.json", "requests.jsonl", "calls.log", "arrived", "out", "err")}
            with open(paths["script.json"], "w") as f:
                json.dump(_script(paths["arrived"] if scenario.mail is True else None), f)
            klatch = write_fake_klatch(tmp)
            env = {"PATH": os.environ["PATH"], "HOME": home, "TERM": "dumb", "KLATCH_ROOM": "team",
                   "KLATCH_BIN": os.path.join(tmp, "nowhere") if scenario.klatch_down else klatch,
                   "FAKE_KLATCH_LOG": paths["calls.log"]}
            if scenario.member:
                env["KLATCH_NAME"] = "w1"
            if scenario.mail is True:
                env["FAKE_MAIL"] = paths["arrived"]
            if scenario.mail == "late":
                env["FAKE_MAIL_AFTER"] = paths["requests.jsonl"]
            server = subprocess.Popen([sys.executable, "-I", SERVER, "--script", paths["script.json"], "--log",
                                       paths["requests.jsonl"]], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                      stderr=subprocess.DEVNULL, text=True)
            harness, leftovers = None, []
            try:
                port = json.loads(server.stdout.readline())["port"]
                argv = launch("http://127.0.0.1:%d/v1" % port, home, work)
                # files, not pipes: a child left behind would hold a pipe open and hang the wait
                with open(paths["out"], "w") as out, open(paths["err"], "w") as err:
                    harness = subprocess.Popen(argv, cwd=work, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=err,
                                               start_new_session=True)
                    harness.wait(timeout=LIMIT)
                end = time.time() + settle
                leftovers = _alive(harness.pid, tmp, {server.pid})
                while leftovers and time.time() < end:
                    time.sleep(0.2)
                    leftovers = _alive(harness.pid, tmp, {server.pid})
            finally:
                if harness is not None:
                    for p in _alive(harness.pid, tmp, {server.pid}):
                        _kill(int(p.split()[0]))
                    harness.wait(timeout=10)
                server.kill()
                server.wait(timeout=10)
                server.stdout.close()
            logged = [json.loads(line) for line in lines(paths["requests.jsonl"]) if line.strip()]
            with open(paths["err"], errors="replace") as f:
                stderr = f.read()
            return Session(harness.returncode, stderr, [e for e in logged if not e["aux"]], lines(paths["calls.log"]),
                           leftovers, "\n".join(lines(os.path.join(work, "out.txt"))).strip())
    return run
