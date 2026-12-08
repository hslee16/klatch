"""The wait for a test server to listen (#1554): it ends at once on the ready line, at once on the server's exit with its
status and stderr, and at the deadline with the server killed. No klatch binary is needed."""
import subprocess
import sys
import tempfile
import time
import unittest

from daemon_wait import await_line, open_log

LISTENING = r"listening on (\S+)\n"


def start(script):
    log = open_log()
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

    def test_the_servers_stderr_is_read_as_utf8_and_a_stray_byte_does_not_end_the_wait(self):
        # #2417: the server writes UTF-8 whatever the locale here, and a path it names need not be UTF-8 at all
        proc, log = start("import sys; sys.stderr.buffer.write(b'bad \\xff\\nlistening on /caf\\xc3\\xa9.sock\\n')")
        self.addCleanup(log.close)
        self.assertEqual(log.encoding.lower(), "utf-8")
        self.assertEqual(await_line(proc, log, LISTENING, "the daemon", 30).group(1), "/café.sock")


if __name__ == "__main__":
    unittest.main()


class TestSharedOffset(unittest.TestCase):
    """The server's stderr file shares its offset with the reader (#1554). Each poll of the wait seeks to 0; a line the
    server writes after that seek must not land at 0 and overwrite what the reader has not yet read."""

    def say(self, log, text):
        subprocess.run([sys.executable, "-c", "import sys; sys.stderr.write(%r)" % text], stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, stderr=log, check=True)

    def test_a_line_written_between_the_readers_seek_and_read_does_not_overwrite_the_ready_line(self):
        log = open_log()
        self.addCleanup(log.close)
        self.say(log, "listening on /x/d.sock\n")
        log.seek(0)  # what a poll does first
        self.say(log, "a later line\n")  # the server speaks in the window before the poll's read, at the offset the seek set
        log.seek(0)  # the next poll
        text = log.read()
        self.assertIn("listening on /x/d.sock\n", text)
        self.assertIn("a later line\n", text)

    def test_the_log_is_opened_for_append_so_no_reader_seek_can_move_a_write(self):
        import fcntl
        import os
        log = open_log()
        self.addCleanup(log.close)
        self.assertTrue(fcntl.fcntl(log.fileno(), fcntl.F_GETFL) & os.O_APPEND)

    def test_a_named_log_is_opened_for_append_too(self):
        import fcntl
        import os
        d = tempfile.mkdtemp()
        self.addCleanup(lambda: __import__("shutil").rmtree(d, ignore_errors=True))
        log = open_log(os.path.join(d, "e.log"))
        self.addCleanup(log.close)
        self.assertTrue(fcntl.fcntl(log.fileno(), fcntl.F_GETFL) & os.O_APPEND)

    def test_a_server_that_keeps_talking_never_loses_its_ready_line_to_the_waiters_polls(self):
        for _ in range(20):
            log = open_log()
            proc = subprocess.Popen([sys.executable, "-c", "import sys\nsys.stderr.write('listening on /x/d.sock\\n')\n"
                                     "for i in range(3000): sys.stderr.write('noise %d\\n' % i)"],
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=log)
            try:
                self.assertEqual(await_line(proc, log, LISTENING, "the daemon", 30).group(1), "/x/d.sock")
            finally:
                proc.kill()
                proc.wait()
                log.close()

    def test_the_tests_that_start_a_server_give_it_an_append_log(self):
        import os
        here = os.path.dirname(os.path.abspath(__file__))
        for name in ("test_conformance.py", "test_http.py"):
            with open(os.path.join(here, name)) as f:
                src = f.read()
            self.assertNotIn('"w+"', src, name + " opens a server log without O_APPEND; use daemon_wait.open_log")
            self.assertNotIn("TemporaryFile(", src, name + " opens a server log without O_APPEND; use daemon_wait.open_log")
