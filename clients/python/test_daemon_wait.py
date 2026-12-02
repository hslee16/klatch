"""The wait for a test server to listen (#1554): it ends at once on the ready line, at once on the server's exit with its
status and stderr, and at the deadline with the server killed. No klatch binary is needed."""
import subprocess
import sys
import tempfile
import time
import unittest

from daemon_wait import await_line

LISTENING = r"listening on (\S+)\n"


def start(script):
    log = tempfile.TemporaryFile("w+")
    proc = subprocess.Popen([sys.executable, "-c", script], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=log)
    return proc, log


class TestAwaitLine(unittest.TestCase):
    def test_the_ready_line_ends_the_wait_even_when_the_server_keeps_running(self):
        proc, log = start("import sys,time; sys.stderr.write('listening on /x/d.sock\\n'); sys.stderr.flush(); time.sleep(30)")
        self.addCleanup(proc.wait)
        self.addCleanup(proc.kill)
        started = time.monotonic()
        self.assertEqual(await_line(proc, log, LISTENING, "the daemon", 30).group(1), "/x/d.sock")
        self.assertLess(time.monotonic() - started, 20)

    def test_a_line_printed_just_before_the_exit_still_counts(self):
        proc, log = start("import sys; sys.stderr.write('listening on /x/d.sock\\n')")
        self.assertEqual(await_line(proc, log, LISTENING, "the daemon", 30).group(1), "/x/d.sock")

    def test_a_server_that_exits_is_reported_at_once_with_its_status_and_stderr(self):
        proc, log = start("import sys; sys.stderr.write('store: could not open the key\\n'); sys.exit(3)")
        started = time.monotonic()
        with self.assertRaises(RuntimeError) as ctx:
            await_line(proc, log, LISTENING, "the daemon", 30)
        msg = str(ctx.exception)
        self.assertLess(time.monotonic() - started, 20, "the exit was not noticed until the deadline")
        self.assertIn("never listened", msg)
        self.assertIn("status 3", msg)
        self.assertIn("store: could not open the key", msg)

    def test_a_half_written_line_is_not_the_ready_line(self):
        proc, log = start("import sys,time; sys.stderr.write('listening on /x/d.so'); sys.stderr.flush(); time.sleep(30)")
        self.addCleanup(proc.wait)
        self.addCleanup(proc.kill)
        with self.assertRaises(RuntimeError) as ctx:
            await_line(proc, log, LISTENING, "the daemon", 0.5)
        self.assertIn("listening on /x/d.so", str(ctx.exception))

    def test_at_the_deadline_the_server_is_killed_and_the_message_says_it_was_still_running(self):
        proc, log = start("import sys,time; sys.stderr.write('starting\\n'); sys.stderr.flush(); time.sleep(30)")
        with self.assertRaises(RuntimeError) as ctx:
            await_line(proc, log, LISTENING, "the daemon", 0.5)
        self.assertIsNotNone(proc.poll(), "the server was left running")
        self.assertIn("still running", str(ctx.exception))
        self.assertIn("starting", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()
