"""No experiment harness leaves a process behind when it is killed with SIGKILL (#2941). Each test starts a harness with a
stand-in that hangs (no model, no spend), kills the harness, and checks that every process it started is gone."""
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest

from helpers import BENCH

EXP = os.path.dirname(BENCH)
# the stand-in ends by itself after a while, so a failing test leaves nothing for ever
STAND_IN = '#!/bin/sh\necho $$ >> "%s"\nsleep 90 &\necho $! >> "%s"\nwait\n'
LEAF = '#!/bin/sh\necho $$ >> "%s"\nexec sleep 90\n'


def alive(pid):
    p = subprocess.run(["ps", "-o", "stat=", "-p", str(pid)], stdout=subprocess.PIPE, text=True)
    return p.stdout.strip() not in ("", "Z")


def wait_until(pred, secs=40):
    end = time.monotonic() + secs
    while time.monotonic() < end:
        got = pred()
        if got:
            return got
        time.sleep(0.1)
    return pred()


class Orphans(unittest.TestCase):
    def setUp(self):
        self.tmp = os.path.realpath(tempfile.mkdtemp(prefix="orphans-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.pids = os.path.join(self.tmp, "pids")
        self.env = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG", "LC_ALL")}
        home = os.path.join(self.tmp, "home")
        os.mkdir(home)
        self.env.update(HOME=home, TMPDIR=self.tmp)

    def script(self, name, text):
        path = os.path.join(self.tmp, name)
        with open(path, "w") as f:
            f.write(text)
        os.chmod(path, 0o755)
        return path

    def stand_in(self, leaf=False):
        return self.script("stand-in", LEAF % self.pids if leaf else STAND_IN % (self.pids, self.pids))

    def started(self):
        try:
            with open(self.pids) as f:
                return [int(x) for x in f.read().split()]
        except OSError:
            return []

    def harness(self, argv):
        out = open(os.path.join(self.tmp, "harness.out"), "w")
        self.addCleanup(out.close)
        p = subprocess.Popen(argv, env=self.env, stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True)
        self.addCleanup(p.wait)
        self.addCleanup(p.kill)
        return p

    def output(self):
        with open(os.path.join(self.tmp, "harness.out")) as f:
            return f.read()[-2000:]

    def python(self, directory, code):
        return self.harness([sys.executable, "-c", "import sys; sys.path.insert(0, %r)\n%s" % (directory, code)])

    def kill_and_check(self, parent, pids):
        def reap():
            for pid in pids:
                if alive(pid):
                    os.kill(pid, signal.SIGKILL)
        self.addCleanup(reap)
        parent.kill()
        parent.wait()
        wait_until(lambda: not any(alive(p) for p in pids), 15)
        self.assertEqual([p for p in pids if alive(p)], [], "left behind after the parent was killed")

    def check_stand_in(self, parent, n):
        got = wait_until(lambda: len(self.started()) >= n and self.started())
        self.assertTrue(got, "the stand-in did not start: " + self.output())
        self.kill_and_check(parent, got)

    def test_guard_waits_for_a_group_that_is_not_there_yet(self):
        # #3501: tmux reports a pane's pid before the pane has made its own process group
        guard = os.path.join(EXP, os.pardir, "proto", "klatch", "tests", "common", "orphan-guard.sh")
        late = "import os, time; time.sleep(1); os.setsid(); time.sleep(60)"
        for name, delay in (("watched one dies after the group is there", 2), ("watched one dies before it", 0.3)):
            with self.subTest(name):
                watch = subprocess.Popen(["sleep", "60"])
                target = subprocess.Popen([sys.executable, "-c", late])
                g = subprocess.Popen(["/bin/sh", guard, str(watch.pid), str(-target.pid), "60"])
                for p in (watch, target, g):
                    self.addCleanup(p.wait)
                    self.addCleanup(p.kill)
                time.sleep(delay)
                watch.kill()
                watch.wait()
                self.assertEqual(target.wait(timeout=10), -signal.SIGKILL)
                g.wait(timeout=10)

    def test_run_py_leaves_no_fake_agent(self):
        script = self.script("fake.json", '{"agents": {"a": [{"op": "hang"}], "b": [{"op": "hang"}]}}')
        p = self.harness([sys.executable, os.path.join(BENCH, "run.py"), "--fixture", "trivial", "--arm", "B0", "--runs",
                          "1", "--driver", "fake", "--fake-script", script, "--suite-id", "t1", "--results-dir",
                          os.path.join(self.tmp, "r"), "--logs-dir", os.path.join(self.tmp, "l"), "--tmp-root", self.tmp,
                          "--seed", "1", "--max-run-usd", "5", "--max-suite-usd", "50", "--wall-s", "60"])

        def agents():
            out = subprocess.run(["ps", "-axo", "pid=,ppid=,command="], stdout=subprocess.PIPE, text=True, errors="replace").stdout
            rows = [line.split(None, 2) for line in out.splitlines()]
            found = [int(r[0]) for r in rows if len(r) == 3 and int(r[1]) == p.pid and "fake_agent.py" in r[2]]
            return found if len(found) >= 2 else None
        got = wait_until(agents)
        self.assertTrue(got, "no fake agents: " + self.output())
        time.sleep(0.5)  # the harness is past the spawn
        self.kill_and_check(p, got)

    def test_repeat_leaves_nothing_of_the_scenario(self):
        repeat = os.path.join(EXP, "variance", "repeat.py")
        p = self.harness([sys.executable, repeat, "--runs", "1", "--", self.stand_in()])
        self.check_stand_in(p, 2)

    def test_dm_adoption_leaves_no_session(self):
        klatch = self.script("klatch", "#!/bin/sh\nexit 0\n")
        self.env.update(KLATCH_BIN=klatch, CLAUDE_BIN=self.stand_in(), PATIENCE="1")
        p = self.harness(["bash", os.path.join(EXP, "dm-adoption", "run.sh"), "--arm", "private"])
        self.check_stand_in(p, 2)

    def test_dm_adoption_killed_by_its_group(self):
        # what repeat.py does on a timeout: timeout(1) is in a group of its own, so the group kill does not reach it
        klatch = self.script("klatch", "#!/bin/sh\nexit 0\n")
        self.env.update(KLATCH_BIN=klatch, CLAUDE_BIN=self.stand_in())
        p = self.harness(["bash", os.path.join(EXP, "dm-adoption", "run.sh"), "--arm", "private"])
        got = wait_until(lambda: len(self.started()) >= 2 and self.started())
        self.assertTrue(got, self.output())
        os.killpg(p.pid, signal.SIGKILL)
        self.kill_and_check(p, got)

    def test_m0_rehearsal_leaves_no_run(self):
        self.script("run.py", "import os, time\nopen(%r, 'a').write('%%d ' %% os.getpid())\ntime.sleep(90)\n" % self.pids)
        p = self.python(BENCH, "import m0_rehearsal as m\nm.HERE = %r\nm.fake_argv = lambda *a, **k: []\n"
                               "m.run_all([{'scenario': 'S1', 'record_scenario': 's1'}], %r, None)" % (self.tmp, self.tmp))
        self.check_stand_in(p, 1)

    def test_run_tests_leaves_no_test_process(self):
        self.script("test_hang.py", "import os, time, unittest\nclass T(unittest.TestCase):\n    def test_hang(self):\n"
                                    "        open(%r, 'a').write('%%d ' %% os.getpid())\n        time.sleep(90)\n" % self.pids)
        p = self.python(BENCH, "import run_tests as r\nr.TESTS = %r\nr.main([])" % self.tmp)
        self.check_stand_in(p, 1)

    def test_pilot_launcher_leaves_no_run(self):
        p = self.python(BENCH, "import pilot_b1\npilot_b1.launch([%r])" % self.stand_in(leaf=True))
        self.check_stand_in(p, 1)

    def test_gate_receiver_leaves_no_session(self):
        recv = os.path.join(EXP, "gates", "recv.py")
        p = self.harness([sys.executable, recv, "--bin", self.stand_in()])
        self.check_stand_in(p, 2)

    @unittest.skipUnless(shutil.which("tmux"), "tmux is not installed")
    def test_gate_tmux_drivers_leave_no_session(self):
        self.env["TMUX_TMPDIR"] = self.tmp  # a tmux server of this test's own
        for name, args in (("tui.py", []), ("wake.py", ["--delay", "1"])):
            with self.subTest(name):
                if os.path.exists(self.pids):
                    os.remove(self.pids)
                p = self.harness([sys.executable, os.path.join(EXP, "gates", name), "--bin", self.stand_in()] + args)
                self.check_stand_in(p, 2)


    @unittest.skipUnless(shutil.which("tmux"), "tmux is not installed")
    def test_gate_tmux_drivers_start_nothing_before_the_guard(self):
        # #3436: tmux starts the pane in its own server; a kill between that and the guard must not leave it behind
        self.env["TMUX_TMPDIR"] = self.tmp

        def tmux(*a):
            return subprocess.run(["tmux", "-L", "gates", *a], env=self.env, stdout=subprocess.PIPE,
                                  stderr=subprocess.DEVNULL, text=True).stdout

        def reap():
            tmux("kill-server")
            for pid in self.started():
                if alive(pid):
                    os.kill(pid, signal.SIGKILL)
        self.addCleanup(reap)
        for name, args in (("tui.py", []), ("wake.py", ["--delay", "1"])):
            with self.subTest(name):
                mark = os.path.join(self.tmp, name + ".guarding")
                driver = os.path.join(EXP, "gates", name)
                p = self.python(EXP, "import runpy, time, orphan_guard\n"
                                     "def held(*a, **k):\n    open(%r, 'w').close(); time.sleep(90)\n"
                                     "orphan_guard.guard = held\n"
                                     "sys.argv = [%r, '--bin', %r] + %r\n"
                                     "runpy.run_path(%r, run_name='__main__')" % (mark, driver, self.stand_in(), args, driver))
                self.assertTrue(wait_until(lambda: os.path.exists(mark)), "no pane: " + self.output())
                time.sleep(1)
                self.assertEqual(self.started(), [], "the command ran before it was guarded")
                p.kill()
                p.wait()
                self.assertTrue(wait_until(lambda: not tmux("list-sessions"), 15), tmux("list-sessions"))

    @unittest.skipUnless(shutil.which("tmux"), "tmux is not installed")
    def test_wake_trial_leaves_no_session(self):
        # #3443: a killed trial must not leave its claude session running; a stand-in claude and klatch, no model
        self.env["TMUX_TMPDIR"] = self.tmp
        bin_dir = os.path.join(self.tmp, "bin")
        os.mkdir(bin_dir)
        os.rename(self.stand_in(), os.path.join(bin_dir, "claude"))
        self.env.update(PATH=bin_dir + os.pathsep + self.env["PATH"], KLATCH_BIN=shutil.which("true"))
        self.addCleanup(subprocess.run, ["tmux", "kill-server"], env=self.env, stderr=subprocess.DEVNULL)
        trial = os.path.join(EXP, "wake", "trial.sh")
        for name, sig in (("the script", signal.SIGKILL), ("its group", None), ("terminated", signal.SIGTERM)):
            with self.subTest(name):
                if os.path.exists(self.pids):
                    os.remove(self.pids)
                p = self.harness(["bash", trial, "none"])
                got = wait_until(lambda: len(self.started()) >= 2 and self.started())
                self.assertTrue(got, "the stand-in did not start: " + self.output())
                if sig is None:
                    os.killpg(p.pid, signal.SIGKILL)
                else:
                    p.send_signal(sig)
                p.wait(timeout=30)
                wait_until(lambda: not any(alive(q) for q in got), 15)
                left = [q for q in got if alive(q)]
                for q in left:
                    os.kill(q, signal.SIGKILL)
                self.assertEqual(left, [], "the session outlived the trial")


if __name__ == "__main__":
    unittest.main()
