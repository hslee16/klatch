"""Tests for the gh-watch launcher state commands (status, ensure).

Split from test_gh_watch.py by area (#1730). Run every gh-watch test with:
python3 -I proto/scripts/test_gh_watch.py (this file alone also runs). Shared fixtures and the loaded
receiver and feed modules live in gh_watch_testlib.py."""
import json
import os
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import LAUNCHER, guard  # noqa: E402


class LauncherStateTests(unittest.TestCase):
    """`gh-watch status` and `gh-watch ensure` (#1335): fake ps, a temporary state dir, an ephemeral port, no gh."""

    FORWARDER = ("gh webhook forward --repo=hslee16/klatch --events=pull_request --url=http://127.0.0.1:%d/hook "
                 "--secret TOPSECRETVALUE")

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = self.tmp.name
        self.state = os.path.join(self.t, "state")
        self.bin = os.path.join(self.t, "bin")
        os.mkdir(self.bin)
        self.ps_out = os.path.join(self.t, "ps.out")
        self.gh_rec = os.path.join(self.t, "gh.ran")
        self.set_ps([])
        for name, body in (("ps", '#!/bin/sh\ncat "%s"\n' % self.ps_out),
                           ("gh", '#!/bin/sh\necho "$@" >> "%s"\nexit 0\n' % self.gh_rec),
                           ("launchctl", '#!/bin/sh\nexit 1\n')):  # no launchd job is loaded unless a test says so (#2296)
            with open(os.path.join(self.bin, name), "w") as f:
                f.write(body)
            os.chmod(os.path.join(self.bin, name), 0o755)
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        self.port = s.getsockname()[1]
        s.close()

    def tearDown(self):
        self.kill_receiver()
        p = getattr(self, "serve_proc", None)
        if p:
            p.wait(timeout=10)
        self.tmp.cleanup()

    def set_ps(self, lines):
        with open(self.ps_out, "w") as f:
            f.write("".join(l + "\n" for l in ["/sbin/launchd", "-zsh", "python3 -I x.py"] + list(lines)))

    def pid(self):
        try:
            with open(os.path.join(self.state, "gh-watch.pid")) as f:
                return int(f.read().strip())
        except (OSError, ValueError):
            return None

    def kill_receiver(self):
        pid = self.pid()
        if pid:
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

    def run_cmd(self, *args):
        env = {"PATH": self.bin + ":/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}
        r = subprocess.run([LAUNCHER, *args, "--out-dir", self.state, "--port", str(self.port)], env=env,
                           capture_output=True, text=True, timeout=60)
        if args[0] == "ensure" and self.pid():
            guard(self.pid())  # `ensure` leaves its receiver running on purpose
        return r

    def make_secret(self):
        os.makedirs(self.state, mode=0o700, exist_ok=True)
        with open(os.path.join(self.state, "secret"), "w") as f:
            f.write("TOPSECRETVALUE\n")
        os.chmod(os.path.join(self.state, "secret"), 0o600)

    def wait_for(self, fn, what):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if fn():
                return
            time.sleep(0.05)
        self.fail("timed out waiting for " + what)

    def start_serve(self):
        self.make_secret()
        env = {"PATH": self.bin + ":/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}
        self.serve_proc = subprocess.Popen([LAUNCHER, "serve", "--out-dir", self.state, "--port", str(self.port)], env=env,
                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        guard(self.serve_proc.pid)
        self.wait_for(lambda: self.run_cmd("status").returncode != 3, "the receiver to listen")
        guard(self.pid())

    def test_status_receiver_down(self):
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("status")
        self.assertEqual(r.returncode, 3, r.stdout + r.stderr)
        self.assertEqual(r.stdout.strip().splitlines()[-1], "gh-watch: receiver down")

    def test_status_stale_pid_file_is_down(self):
        os.makedirs(self.state, mode=0o700)
        dead = subprocess.Popen(["/usr/bin/true"])
        dead.wait()
        with open(os.path.join(self.state, "gh-watch.pid"), "w") as f:
            f.write("%d\n" % dead.pid)
        r = self.run_cmd("status")
        self.assertEqual(r.returncode, 3)

    def test_status_ok_hides_forwarder_arguments(self):
        self.start_serve()
        self.assertIsNotNone(self.pid(), "serve wrote no pid file")
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("status")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertEqual(r.stdout.strip().splitlines()[-1], "gh-watch: ok")
        for word in ("TOPSECRETVALUE", "--secret", "--events"):
            self.assertNotIn(word, r.stdout + r.stderr)
        self.assertFalse(os.path.exists(self.gh_rec), "status ran gh")

    # --- the last post to the room, from the receiver's own post-state.json, never the store (#1337) ---

    def write_post_state(self, **kw):
        state = {"last_ok": None, "first_fail": None, "last_fail": None, "last_event": None, "fails": 0, "unsent": 0}
        state.update(kw)
        with open(os.path.join(self.state, "post-state.json"), "w") as f:
            json.dump(state, f)

    def status_with_forwarder(self):
        self.start_serve()
        self.set_ps([self.FORWARDER % self.port])
        return self.run_cmd("status")

    def test_status_says_when_no_post_has_been_recorded(self):
        r = self.status_with_forwarder()
        self.assertIn("last post to the room: none recorded", r.stdout)
        self.assertEqual(r.returncode, 0, r.stdout)

    def test_status_reports_the_age_of_the_last_successful_post(self):
        self.start_serve()
        self.write_post_state(last_ok=time.time() - 120, last_event=time.time() - 100)
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("status")
        self.assertRegex(r.stdout, r"last post to the room: 1[12]\d s ago")
        self.assertNotIn("ALERT", r.stdout)
        self.assertEqual(r.returncode, 0, r.stdout)

    def test_status_alerts_when_posts_keep_failing_for_a_window(self):
        self.start_serve()
        now = time.time()
        self.write_post_state(last_ok=now - 10800, first_fail=now - 7200, last_fail=now - 60, last_event=now - 60,
                              fails=9, unsent=9)
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("status")
        self.assertIn("ALERT gh-watch: events were received but no post to the room has succeeded", r.stdout)
        self.assertEqual(r.stdout.strip().splitlines()[-1], "gh-watch: posts failing")
        self.assertEqual(r.returncode, 6, r.stdout)

    def test_status_does_not_alert_on_a_failure_inside_the_window(self):
        self.start_serve()
        now = time.time()
        self.write_post_state(last_ok=now - 600, first_fail=now - 30, last_fail=now - 30, last_event=now - 30, fails=1)
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("status")
        self.assertNotIn("ALERT", r.stdout)
        self.assertEqual(r.returncode, 0, r.stdout)

    def test_status_with_a_damaged_post_state_file_still_runs(self):
        self.start_serve()
        with open(os.path.join(self.state, "post-state.json"), "w") as f:
            f.write("{not json")
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("status")
        self.assertIn("last post to the room: none recorded", r.stdout)
        self.assertEqual(r.returncode, 0, r.stdout)

    def test_status_forwarder_down(self):
        self.start_serve()
        for lines in ([], ["gh webhook forward --repo=someone/else --secret X"], ["vim gh-webhook-forward-notes"]):
            self.set_ps(lines)
            r = self.run_cmd("status")
            self.assertEqual(r.returncode, 4, r.stdout + r.stderr)
            self.assertEqual(r.stdout.strip().splitlines()[-1], "gh-watch: forwarder down")
        self.assertFalse(os.path.exists(self.gh_rec))

    def test_status_forwarder_down_stale_webhook_is_exit_5(self):
        self.start_serve()
        with open(os.path.join(self.state, "forwarder.stale"), "w") as f:
            f.write("stale webhook on the repository: run gh-watch clean-hooks\n")
        self.set_ps([])
        r = self.run_cmd("status")
        self.assertEqual(r.returncode, 5, r.stdout + r.stderr)
        self.assertEqual(r.stdout.strip().splitlines()[-1], "gh-watch: forwarder down: stale webhook")
        self.assertIn("gh-watch clean-hooks", r.stdout)
        # a running forwarder wins over a leftover marker
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("status")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertFalse(os.path.exists(self.gh_rec), "status ran gh")

    def test_status_receiver_down_beats_stale_marker(self):
        os.makedirs(self.state, mode=0o700)
        with open(os.path.join(self.state, "forwarder.stale"), "w") as f:
            f.write("x\n")
        r = self.run_cmd("status")
        self.assertEqual(r.returncode, 3, r.stdout + r.stderr)

    def test_status_reports_log_age(self):
        self.start_serve()
        r = self.run_cmd("status")
        self.assertIn("no log lines", r.stdout)
        with open(os.path.join(self.state, "gh-watch.log"), "a") as f:
            f.write("2026-11-22T10:00:00Z INFO hello\n")
        os.utime(os.path.join(self.state, "gh-watch.log"), (time.time() - 120, time.time() - 120))
        r = self.run_cmd("status")
        self.assertRegex(r.stdout, r"last log line: 1[12]\d s ago")

    def test_serve_removes_pid_file_when_receiver_dies(self):
        self.start_serve()
        pid = self.pid()
        os.kill(pid, signal.SIGKILL)
        self.wait_for(lambda: not os.path.exists(os.path.join(self.state, "gh-watch.pid")), "the pid file to go")
        self.assertEqual(self.run_cmd("status").returncode, 3)

    def test_ensure_starts_receiver_only_and_hints_forwarder(self):
        r = self.run_cmd("ensure")
        self.assertEqual(r.returncode, 4, r.stdout + r.stderr)
        self.assertEqual(os.path.isdir(self.state), True)
        self.assertEqual(stat.S_IMODE(os.stat(os.path.join(self.state, "secret")).st_mode), 0o600)
        with open(os.path.join(self.state, "secret")) as f:
            secret = f.read().strip()
        self.assertGreaterEqual(len(secret), 32)
        self.assertNotIn(secret, r.stdout + r.stderr)
        self.assertIn("forward-command", r.stdout)
        self.assertTrue(os.path.exists(os.path.join(self.state, "serve.out")))
        pid = self.pid()
        self.assertIsNotNone(pid)
        self.assertEqual(self.run_cmd("status").returncode, 4, "receiver should be up")
        self.assertFalse(os.path.exists(self.gh_rec), "ensure ran gh")
        r2 = self.run_cmd("ensure")
        self.assertEqual(r2.returncode, 4)
        self.assertEqual(self.pid(), pid, "a second receiver was started")
        with open(os.path.join(self.state, "secret")) as f:
            self.assertEqual(f.read().strip(), secret, "ensure replaced the secret")

    def set_launchctl(self, loaded_labels, programs=None):
        """A launchctl stand-in: `print gui/UID/LABEL` succeeds for the loaded labels and prints `program = PATH` when given."""
        programs = programs or {}
        cases = "".join('  *"%s") echo "\tprogram = %s"; exit 0 ;;\n' % (l, programs.get(l, "/bin/sh")) for l in loaded_labels)
        body = '#!/bin/sh\ncase "$2" in\n%s  *) exit 1 ;;\nesac\n' % cases
        with open(os.path.join(self.bin, "launchctl"), "w") as f:
            f.write(body)
        os.chmod(os.path.join(self.bin, "launchctl"), 0o755)

    def test_status_names_a_loaded_launchd_job_whose_program_does_not_exist(self):
        gone = os.path.join(self.t, "old-checkout", "proto", "scripts", "gh-watch-forward")
        self.set_launchctl(["dev.klatch.gh-watch-forwarder"], {"dev.klatch.gh-watch-forwarder": gone})
        r = self.run_cmd("status")
        self.assertIn("launchd forwarder job (dev.klatch.gh-watch-forwarder): loaded", r.stdout)
        self.assertIn("program missing", r.stdout)
        self.assertIn(gone, r.stdout)
        self.assertIn("install-launchd", r.stdout)

    def test_status_does_not_complain_when_the_launchd_program_exists(self):
        self.set_launchctl(["dev.klatch.gh-watch-forwarder"], {"dev.klatch.gh-watch-forwarder": "/bin/sh"})
        r = self.run_cmd("status")
        self.assertNotIn("program missing", r.stdout)

    def test_ensure_does_not_start_a_nohup_receiver_beside_a_loaded_launchd_job(self):
        self.set_launchctl(["dev.klatch.gh-watch-receiver"])
        r = self.run_cmd("ensure")
        self.assertEqual(r.returncode, 3, r.stdout + r.stderr)
        self.assertIn("launchd receiver job", r.stdout + r.stderr)
        self.assertIn("launchctl print", r.stdout + r.stderr)
        self.assertIsNone(self.pid(), "ensure started a receiver beside the launchd job")
        self.assertFalse(os.path.exists(os.path.join(self.state, "serve.out")))

    def test_ensure_still_starts_a_receiver_when_no_launchd_job_is_loaded(self):
        self.set_launchctl([])
        r = self.run_cmd("ensure")
        self.assertEqual(r.returncode, 4, r.stdout + r.stderr)
        self.assertIsNotNone(self.pid())

    def test_ensure_says_why_when_the_claim_refuses_the_receiver(self):
        """#1601: a receiver refused by another holder's watch:gh claim exits 2; ensure must say so and for how long."""
        fake = os.path.join(self.t, "klatch")
        with open(fake, "w") as f:
            f.write('#!/bin/sh\necho "Error: refused: watch:gh is claimed by o for another 5s" >&2\nexit 1\n')
        os.chmod(fake, 0o755)
        home = os.path.join(self.t, "khome")
        os.mkdir(home)
        env = {"PATH": self.bin + ":/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t, "KLATCH_HOME": home}
        r = subprocess.run([LAUNCHER, "ensure", "--out-dir", self.state, "--port", str(self.port), "--klatch-bin", fake,
                            "--as-member", "m", "--room", "r"], env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 3, r.stdout + r.stderr)
        self.assertIn("receiver: down", r.stdout)
        self.assertIn("refused", r.stdout)
        self.assertIn("watch:gh", r.stdout)
        self.assertIn("90 s", r.stdout)
        self.assertIn("run gh-watch ensure again", r.stdout)

    def test_ensure_wait_is_not_ended_by_a_title_that_says_watcher_claim(self):
        """#2534: the wait for the claim verdict matches the receiver's own fixed lines, not free text from GitHub."""
        fake = os.path.join(self.t, "klatch")
        with open(fake, "w") as f:
            f.write('#!/bin/sh\nsleep 3\necho "Error: refused: watch:gh is claimed by o for another 5s" >&2\nexit 1\n')
        os.chmod(fake, 0o755)
        home = os.path.join(self.t, "khome")
        os.mkdir(home)
        env = {"PATH": self.bin + ":/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t, "KLATCH_HOME": home}
        log = os.path.join(self.state, "gh-watch.log")

        def event_line():
            time.sleep(1)
            with open(log, "a") as f:
                f.write("2026-12-09T00:00:00Z INFO pull_request #1 opened: a watcher claim title\n")

        t = threading.Thread(target=event_line)
        t.start()
        r = subprocess.run([LAUNCHER, "ensure", "--out-dir", self.state, "--port", str(self.port), "--klatch-bin", fake,
                            "--as-member", "m", "--room", "r"], env=env, capture_output=True, text=True, timeout=60)
        t.join()
        self.assertEqual(r.returncode, 3, r.stdout + r.stderr)
        self.assertIn("receiver: down", r.stdout)

    def test_ensure_reports_other_failures_from_serve_out(self):
        env = {"PATH": self.bin + ":/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}
        t0 = time.monotonic()
        r = subprocess.run([LAUNCHER, "ensure", "--out-dir", self.state, "--port", str(self.port), "--klatch-bin", "/bin/true"],
                           env=env, capture_output=True, text=True, timeout=60)
        took = time.monotonic() - t0
        self.assertEqual(r.returncode, 3, r.stdout + r.stderr)
        self.assertIn("did not start", r.stdout)
        self.assertIn("serve.out", r.stdout)
        # a receiver that ended is noticed at once, not after the ten second wait for its port (#3124)
        self.assertLess(took, 6, "ensure waited %.1f s for a receiver that had already ended" % took)

    def test_ensure_ok_when_forwarder_present(self):
        self.set_ps([self.FORWARDER % self.port])
        r = self.run_cmd("ensure")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertEqual(r.stdout.strip().splitlines()[-1], "gh-watch: ok")
        self.assertNotIn("TOPSECRETVALUE", r.stdout)

    def test_ensure_source_never_names_gh(self):
        with open(LAUNCHER) as f:
            src = f.read()
        self.assertIn("cmd_ensure()", src)
        body = src.split("cmd_ensure()")[1].split("\n}\n")[0]
        for line in body.splitlines():
            code = line.split("#")[0]
            self.assertNotRegex(code, r"(^|[\s;|&(])gh\s", "ensure must not run gh: " + line)
            self.assertNotIn("webhook forward", code.replace("forward-command", ""))


if __name__ == "__main__":
    unittest.main(verbosity=1)
