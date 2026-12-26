"""#2964: a stream line is stamped when the agent wrote it, not when the watch loop read it, so lines of different agents keep
their order however late the loop passes. Real child processes, no model, no spend."""
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

from helpers import BENCH  # noqa: F401
import relay
import runpoll

SAY = "import sys, time; print(sys.argv[1], flush=True); time.sleep(float(sys.argv[2]))"


class Run(runpoll.PollSupport):
    def __init__(self, tmp, keys):
        self.log_dir, self.t0 = tmp, time.monotonic()
        self.procs, self.offs, self.partial, self.stamps, self.relays = {}, {}, {}, {}, {}
        self.states = {k: mock.Mock() for k in keys}
        for k in keys:  # the order the loop reads the sessions in
            self.procs[k], self.offs[k], self.partial[k], self.stamps[k] = None, 0, b"", []
            open(self.log_path(k, "stream"), "wb").close()

    def log_path(self, key, kind):
        return "%s/%s.%s" % (self.log_dir, key, kind)

    def say(self, key, text, hold_s=0.0):
        p = subprocess.Popen([sys.executable, "-I", "-c", SAY, text, str(hold_s)], stdout=subprocess.PIPE)
        self.procs[key] = p
        self.relays[key] = relay.Relay(p.stdout, self.log_path(key, "stream"))
        return p


def written(run, key, n=1):
    end = time.monotonic() + 30
    while len(run.relays[key].times) < n and time.monotonic() < end:
        time.sleep(0.01)


class WriteTimes(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(lambda: shutil.rmtree(self.tmp, ignore_errors=True))
        self.run_ = Run(self.tmp, ["a", "b"])
        self.addCleanup(lambda: [(p.kill(), p.wait()) for p in self.run_.procs.values() if p])

    def test_a_late_pass_keeps_the_order_the_lines_were_written_in(self):
        self.run_.say("b", "ask", 30)
        written(self.run_, "b")
        time.sleep(0.2)
        self.run_.say("a", "answer", 30)
        written(self.run_, "a")
        time.sleep(0.5)  # the loop is late: it reads a's line first
        read_at = time.monotonic() - self.run_.t0
        self.run_.pump()
        ask, answer = self.run_.stamps["b"][0], self.run_.stamps["a"][0]
        self.assertLess(ask, answer)
        self.assertLess(answer, read_at - 0.4)
        self.assertEqual(self.run_.watch_loop()["line_times"], "written")

    def test_the_last_lines_of_a_session_that_ended_are_read_in_the_next_pass(self):
        p = self.run_.say("a", "done")
        p.wait()
        self.run_.pump()
        self.assertEqual(len(self.run_.stamps["a"]), 1)

    def test_a_child_that_keeps_the_pipe_open_does_not_hold_every_pass_up(self):
        code = ("import subprocess, sys; print('x', flush=True); "
                "print(subprocess.Popen([sys.executable, '-I', '-c', 'import time; time.sleep(30)']).pid, flush=True)")
        p = subprocess.Popen([sys.executable, "-I", "-c", code], stdout=subprocess.PIPE)
        self.run_.procs["a"] = p
        self.run_.relays["a"] = relay.Relay(p.stdout, self.run_.log_path("a", "stream"))
        p.wait()
        written(self.run_, "a", 2)
        with open(self.run_.log_path("a", "stream"), "rb") as f:
            child = int(f.read().split()[1])
        self.addCleanup(os.kill, child, signal.SIGKILL)
        self.run_.pump()
        started = time.monotonic()
        self.run_.pump()
        self.assertLess(time.monotonic() - started, relay.DRAIN_S / 2)


if __name__ == "__main__":
    unittest.main()
