"""The behaviour kit (#3100) run against a toy adapter: a good one passes every behaviour, and one broken in any single way
fails the behaviour that names the break. No harness, node, server or network is needed."""
import os
import signal
import subprocess
import sys
import tempfile
import unittest

import harness_behaviours as K


def toy(broken=None):
    """An adapter that answers each scenario from memory, correct unless `broken` names a fault."""
    def run(s):
        mark = "" if not (s.member or broken == "not_inert") or s.klatch_down else K.CONVENTION
        if broken == "twice":
            mark = mark * 2
        requests = [{"turn": 0, "system": "base " + mark, "messages": [{"role": "user", "content": "go"}]},
                    {"turn": 1, "system": "base " + mark, "messages": [{"role": "tool", "content": "ok"}]}]
        calls = [] if s.klatch_down or not (s.member or broken == "not_inert") else [
            "join team", "hook --no-join --checkpoint --event SessionEnd"]
        if broken == "kept":
            calls = calls[:1]
        if s.mail and broken != "lost":
            requests[0 if broken == "early" else 1]["messages"].append({"role": "user", "content": K.PING})
        if (broken == "extra" and s.mail == "late") or (broken == "stops" and s.klatch_down):
            requests = requests + [dict(requests[1], turn=2)] if broken == "extra" else requests[:1]
        leftovers = ["123 sleep 60"] if broken == "leaks" else []
        return K.Session(1 if broken == "stops" and s.klatch_down else 0, "", requests, calls, leftovers)
    return run


def results(broken):
    """The behaviour names that fail for this toy."""
    failed = []
    for name, check in K.BEHAVIOURS:
        try:
            check(unittest.TestCase(), toy(broken))
        except AssertionError:
            failed.append(name)
    return failed


class Kit(unittest.TestCase):
    def test_the_list_names_every_behaviour_of_the_ticket(self):
        self.assertEqual([n for n, _ in K.BEHAVIOURS], [
            "convention_once", "inert_without_member", "klatch_down", "mail_reaches_next_request",
            "nothing_after_last_turn", "claims_released_at_exit", "no_process_left"])

    def test_a_correct_adapter_passes_every_behaviour(self):
        self.assertEqual(results(None), [])

    def test_each_fault_fails_the_behaviour_that_names_it(self):
        for broken, name in [("twice", "convention_once"), ("not_inert", "inert_without_member"), ("stops", "klatch_down"),
                             ("early", "mail_reaches_next_request"), ("lost", "mail_reaches_next_request"),
                             ("extra", "nothing_after_last_turn"), ("kept", "claims_released_at_exit"),
                             ("leaks", "no_process_left")]:
            with self.subTest(broken):
                self.assertIn(name, results(broken))

    def test_the_scripted_runner_drives_a_command_line_harness_and_finds_what_it_leaves_behind(self):
        def launch(leave):
            return lambda base, home, work: [sys.executable, "-I", "-c", STUB, base, leave]

        for leave, left in (("", 0), ("sleep", 1)):
            with self.subTest(leave):
                s = K.scripted(launch(leave), settle=1)(K.Scenario())
                self.assertEqual((s.returncode, s.wrote, [r["turn"] for r in s.requests]), (0, K.WROTE, [0, 1]), s.stderr)
                self.assertEqual(len(s.leftovers), left, s.leftovers)


# a harness of a few lines: two requests to the fake model, the scripted command in between, and optionally a child left over
STUB = """
import json, subprocess, sys, urllib.request
messages = [{"role": "user", "content": "go"}]
for turn in (0, 1):
    body = {"model": "fake-model", "messages": messages, "tools": [{"type": "function", "function": {"name": "bash"}}]}
    req = urllib.request.Request(sys.argv[1] + "/chat/completions", json.dumps(body).encode(), {"Content-Type": "application/json"})
    reply = json.load(urllib.request.urlopen(req, timeout=30))["choices"][0]["message"]
    messages.append(reply)
    for call in reply.get("tool_calls") or []:
        command = json.loads(call["function"]["arguments"])["command"]
        subprocess.run(["sh", "-c", command], check=True, stdin=subprocess.DEVNULL)
        messages.append({"role": "tool", "tool_call_id": call["id"], "content": "ok"})
if sys.argv[2]:
    subprocess.Popen(["sleep", "60"], stdin=subprocess.DEVNULL)
"""


class Leftovers(unittest.TestCase):
    """What `scripted` still counts as a session's process (#3380)."""

    def test_a_detached_child_working_in_the_session_directory_is_found(self):
        # like omp's worker daemon: its own group, a command line that does not name the directory, its cwd under it
        with tempfile.TemporaryDirectory() as tmp:
            child = subprocess.Popen([sys.executable, "-I", "-c", "import time; time.sleep(60)"], cwd=tmp,
                                     stdin=subprocess.DEVNULL, start_new_session=True)
            try:
                found = [int(line.split()[0]) for line in K._alive(-1, tmp, set())]
                self.assertIn(child.pid, found)
                self.assertNotIn(os.getpid(), found)
            finally:
                os.kill(child.pid, signal.SIGKILL)
                child.wait(timeout=10)


if __name__ == "__main__":
    unittest.main()
