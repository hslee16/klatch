"""Pi and omp against a real klatch (#3185, #3194): a real harness binary, the scripted fake model of #3075, a real klatch binary
and a temporary store. Nothing here uses a real model, a credential or the network, and the harness HOME is a temporary one.

The unit tests of test_pi_omp_extension.py use a fake klatch; these show what the real binary does with what the extension
sends. Skipped unless KLATCH_BIN names a klatch binary (and, per class, `pi` or `omp` is installed)."""
import json
import os
import signal
import subprocess
import tempfile
import time
import unittest

import test_fake_model_server_harness as H
from test_pi_omp_extension import EXT

KLATCH_BIN = os.environ.get("KLATCH_BIN")

WRITE = {"model": "fake-model", "aux": {"text": "ok"}, "default": [
    {"tool_calls": [{"name": "write", "arguments": {"path": "held.txt", "content": "from-the-model"}}]},
    {"text": "done"}]}

# a session that stays alive long enough for the test to look at it and kill it
LONG = {"model": "fake-model", "aux": {"text": "ok"}, "default": [
    {"tool_calls": [{"name": "bash", "arguments": {"command": "sleep 40"}}]},
    {"text": "done"}]}


def descendants(pid):
    """The pids below `pid` (children, their children, ...), read from the process table."""
    out = subprocess.run(["ps", "-axo", "pid=,ppid="], capture_output=True, text=True).stdout
    kids = {}
    for line in out.splitlines():
        a, b = line.split()
        kids.setdefault(int(b), []).append(int(a))
    found, todo = [], [pid]
    while todo:
        for k in kids.get(todo.pop(), []):
            found.append(k)
            todo.append(k)
    return found


def wait_for(fn, seconds=30):
    end = time.time() + seconds
    while time.time() < end:
        got = fn()
        if got:
            return got
        time.sleep(0.2)
    return None


class RealKlatchHarness(H.HarnessCase):
    """A real harness with the extension, a real klatch, and a second member `w2` driven by the test."""

    script = WRITE

    def setUp(self):
        if not KLATCH_BIN or not os.path.exists(KLATCH_BIN):
            self.skipTest("KLATCH_BIN does not name a klatch binary")
        saved = H.SCRIPT
        H.SCRIPT = self.script
        try:
            super().setUp()
        finally:
            H.SCRIPT = saved
        self.kh = os.path.join(self.tmp.name, "klatch-home")
        self.keys = os.path.join(self.tmp.name, "keys")
        os.makedirs(self.kh)
        os.makedirs(self.keys, mode=0o700)
        self.procs = []
        self.leftovers = []

    def tearDown(self):
        # what the harness started (a tool's `sleep`, a worker) is in a session of its own: kill it by pid, so nothing outlives the test
        for p in self.procs:
            self.leftovers += descendants(p.pid)
        for pid in self.leftovers:
            try:
                os.kill(pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                pass
        for p in self.procs:
            # the whole group: the harness and what its tools started (the model's `sleep`), so nothing outlives the test
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                pass
            p.wait(timeout=10)
            p.stdout.close()
            p.stderr.close()
        super().tearDown()

    def tools_of(self, pid):
        """What the harness started for the model's tool call, once it has: the scripted `sleep` runs under it."""
        def sleeping():
            table = subprocess.run(["ps", "-axo", "pid=,command="], capture_output=True, text=True, errors="replace").stdout
            below = set(descendants(pid))
            return any(int(l.split(None, 1)[0]) in below and l.split(None, 1)[1].startswith("sleep ")
                       for l in table.splitlines() if l.strip())

        wait_for(sleeping, 20)
        return descendants(pid)

    def env(self, name, **more):
        e = {"PATH": os.environ["PATH"], "HOME": self.home, "TERM": "dumb", "KLATCH_HOME": self.kh,
             "KLATCH_KEY_DIR": self.keys, "KLATCH_NAME": name, "KLATCH_BIN": KLATCH_BIN, "KLATCH_ROOM": "team"}
        e.update(more)
        return e

    def klatch(self, *args, name="w2"):
        return subprocess.run([KLATCH_BIN, *args], env=self.env(name), cwd=self.work, capture_output=True, text=True,
                              stdin=subprocess.DEVNULL, timeout=60)

    def start_harness(self, **more):
        p = subprocess.Popen([self.binary, "-p", "--no-session", "-e", EXT, "--model", "fake/fake-model", "go"],
                             cwd=self.work, env=self.env("w1", **more), stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True)
        self.procs.append(p)
        return p


class Enforce(RealKlatchHarness):
    """#3194: the model's `write` of a path another member holds is blocked only when KLATCH_ENFORCE=1."""

    def run_write(self, **more):
        self.klatch("join", "team")
        self.klatch("claim", "team", "held.txt", "--reason", "editing the parser")
        self.assertIn("held.txt", self.klatch("claims", "team").stdout)
        p = self.start_harness(**more)
        out, err = p.communicate(timeout=self.LIMIT)
        return p.returncode, out, err

    def check_blocked(self):
        code, out, err = self.run_write(KLATCH_ENFORCE="1")
        self.assertEqual(code, 0, err[-800:])
        self.assertFalse(os.path.exists(os.path.join(self.work, "held.txt")), "the write went through")
        results = [json.dumps(e["messages"][-1]) for e in self.logged() if not e["aux"] and e["messages"][-1]["role"] == "tool"]
        self.assertTrue(results, "no tool result reached the model")
        self.assertIn("w2", results[0], "the model was not told who holds the path: " + results[0][:400])

    def check_goes_through_without_the_variable(self):
        code, out, err = self.run_write()
        self.assertEqual(code, 0, err[-800:])
        with open(os.path.join(self.work, "held.txt")) as f:
            self.assertEqual(f.read(), "from-the-model")

    def check_a_path_nobody_holds_goes_through(self):
        self.klatch("join", "team")
        self.klatch("claim", "team", "other.txt")
        code, out, err = self.start_and_wait(KLATCH_ENFORCE="1")
        self.assertEqual(code, 0, err[-800:])
        self.assertTrue(os.path.exists(os.path.join(self.work, "held.txt")))

    def start_and_wait(self, **more):
        p = self.start_harness(**more)
        out, err = p.communicate(timeout=self.LIMIT)
        return p.returncode, out, err


class Bind(RealKlatchHarness):
    """#3185: the harness binds its session, and a killed harness reads as ended to `claims --probe`."""

    script = LONG

    def records(self):
        d = os.path.join(self.kh, "harness", "piomp")
        if not os.path.isdir(d):
            return []
        out = []
        for n in os.listdir(d):
            if n.endswith(".json"):
                with open(os.path.join(d, n)) as f:
                    out.append(json.load(f))
        return out

    def check_killed_harness_reads_as_ended(self):
        p = self.start_harness()
        recs = wait_for(self.records, 30)
        self.assertTrue(recs, "no session record appeared; stderr so far: %s" % (p.poll(),))
        rec = recs[0]
        self.assertTrue(rec["sessionId"])
        self.assertTrue(rec.get("program"), rec)
        pid = int(rec["pid"])
        os.kill(pid, 0)  # the recorded process is alive
        self.leftovers += self.tools_of(pid)
        # the member w1 holds a claim; while the harness runs it is not read as ended
        self.assertEqual(self.klatch("claim", "team", "src/a.rs", name="w1").returncode, 0)
        alive = self.klatch("claims", "team", "--probe").stdout
        self.assertIn("src/a.rs", alive)
        self.assertNotIn("holder session ended", alive)
        os.kill(pid, signal.SIGKILL)
        ended = wait_for(lambda: "holder session ended" in self.klatch("claims", "team", "--probe").stdout, 30)
        self.assertTrue(ended, self.klatch("claims", "team", "--probe").stdout)

    def seconds_left(self, room, path):
        out = self.klatch("claims", room, "--json").stdout
        rows = [json.loads(l) for l in out.splitlines() if l.strip().startswith("{")]
        return [r["seconds_left"] for r in rows if r["path"] == path][0]

    def check_room_lease_grace_shortens_a_gone_holders_claim(self):
        """#3187: the room creator (w2) sets 30 s for `team`; a killed holder's claim there is cut to it, one in a room
        with no setting is cut to the default grace."""
        self.klatch("join", "team")  # w2 creates the room: its grantor
        self.klatch("join", "plain")
        self.assertEqual(self.klatch("lease-grace", "team", "30").returncode, 0)
        p = self.start_harness()
        recs = wait_for(self.records, 30)
        self.assertTrue(recs, "no session record appeared")
        self.assertEqual(self.klatch("join", "plain", name="w1").returncode, 0)
        for room in ("team", "plain"):
            self.assertEqual(self.klatch("claim", room, "src/a.rs", name="w1").returncode, 0)
        self.leftovers += self.tools_of(int(recs[0]["pid"]))
        os.kill(int(recs[0]["pid"]), signal.SIGKILL)
        self.assertTrue(wait_for(lambda: "holder session ended" in self.klatch("claims", "team", "--probe").stdout, 30))
        for room in ("team", "plain"):
            self.klatch("claim", room, "src/a.rs")  # a waiter asks: the gone holder's claim is cut to the grace
        short, default = self.seconds_left("team", "src/a.rs"), self.seconds_left("plain", "src/a.rs")
        self.assertLessEqual(short, 35, "the room's grace was not applied: %s s left" % short)
        self.assertGreater(default, 60, "the other room should keep the default grace: %s s left" % default)


class EnforcePi(Enforce):
    binary = "pi"
    write_model_file = H.TestPi.write_model_file

    def test_a_write_of_a_held_path_is_blocked_and_the_model_is_told_who_holds_it(self):
        self.check_blocked()

    def test_without_the_variable_the_write_goes_through(self):
        self.check_goes_through_without_the_variable()

    def test_a_write_of_a_path_nobody_holds_goes_through(self):
        self.check_a_path_nobody_holds_goes_through()


class EnforceOmp(Enforce):
    binary = "omp"
    write_model_file = H.TestOmp.write_model_file

    def test_a_write_of_a_held_path_is_blocked_and_the_model_is_told_who_holds_it(self):
        self.check_blocked()

    def test_without_the_variable_the_write_goes_through(self):
        self.check_goes_through_without_the_variable()

    def test_a_write_of_a_path_nobody_holds_goes_through(self):
        self.check_a_path_nobody_holds_goes_through()


class BindPi(Bind):
    binary = "pi"
    write_model_file = H.TestPi.write_model_file

    def test_a_killed_pi_reads_as_ended(self):
        self.check_killed_harness_reads_as_ended()

    def test_the_room_lease_grace_cuts_a_killed_pis_claim(self):
        self.check_room_lease_grace_shortens_a_gone_holders_claim()


class BindOmp(Bind):
    binary = "omp"
    write_model_file = H.TestOmp.write_model_file

    def test_a_killed_omp_reads_as_ended(self):
        self.check_killed_harness_reads_as_ended()

    def test_the_room_lease_grace_cuts_a_killed_omps_claim(self):
        self.check_room_lease_grace_shortens_a_gone_holders_claim()


# the base classes are not run on their own
del Enforce, Bind, RealKlatchHarness

if __name__ == "__main__":
    unittest.main()
