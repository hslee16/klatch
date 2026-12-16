"""#2964: asks.py orders lines of different agents by when the harness READ them, so each run records how far apart the watch
loop's passes were and a run with a long stall is flagged in its record and notes. Scoring is unchanged. No model, no spend."""
import shutil
import tempfile
import time
import unittest
from unittest import mock

from helpers import BENCH  # noqa: F401
import runexec
import runpoll
import schema
from test_run_fake import Base


class FakeRun(runpoll.PollSupport):
    def __init__(self, tmp):
        self.log_dir, self.t0 = tmp, 100.0
        self.procs, self.offs, self.partial, self.stamps = {"a": None}, {"a": 0}, {"a": b""}, {"a": []}
        self.states = {"a": mock.Mock()}

    def log_path(self, key, kind):
        return "%s/%s.%s" % (self.log_dir, key, kind)


class Passes(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(lambda: shutil.rmtree(self.tmp, ignore_errors=True))
        self.run_ = FakeRun(self.tmp)

    def pass_at(self, t, text=b""):
        with open(self.run_.log_path("a", "stream"), "ab") as f:
            f.write(text)
        with mock.patch("runpoll.time.monotonic", return_value=t):
            self.run_.pump()
        return self.run_.watch_loop()

    def test_the_first_pass_is_measured_from_the_start_of_the_agents(self):
        self.assertEqual(self.pass_at(101.5, b"one\n"), {"max_gap_s": 1.5, "stalls": 1, "stall_s": runpoll.STALL_S})

    def test_passes_close_together_are_no_stall(self):
        for i in range(1, 4):
            w = self.pass_at(100.0 + i * 0.25, b"x\n")
        self.assertEqual((w["max_gap_s"], w["stalls"]), (0.25, 0))

    def test_every_long_gap_is_counted_and_the_longest_kept(self):
        self.pass_at(105.0, b"x\n")
        self.pass_at(105.1, b"x\n")
        w = self.pass_at(107.1, b"x\n")
        self.assertEqual((w["max_gap_s"], w["stalls"]), (5.0, 2))

    def test_a_long_gap_after_which_nothing_was_read_cannot_misorder_and_is_not_counted(self):
        w = self.pass_at(105.0, b"part of a line")
        self.assertEqual((w["max_gap_s"], w["stalls"]), (0.0, 0))
        w = self.pass_at(105.1, b"\n")
        self.assertEqual(w["stalls"], 0)

    def test_after_the_agents_are_dead_the_gap_ends_at_their_death(self):
        self.pass_at(100.1, b"x\n")
        self.run_.agents_dead_t = 100.3
        w = self.pass_at(130.0, b"x\n")  # the settle pass, held up by the hidden checker's thread
        self.assertEqual((w["max_gap_s"], w["stalls"]), (0.2, 0))


class Records(Base):
    def one(self, stall_s, delay):
        real, done = runexec.RunExecution.pump, []

        def pump(run):
            if not done:
                done.append(1)
                time.sleep(delay)
            real(run)

        with mock.patch.object(runpoll, "STALL_S", stall_s), mock.patch.object(runexec.RunExecution, "pump", pump):
            code, out, err = self.go(self.argv("B0", 1))
        self.assertEqual(code, 0, out + err)
        r = self.records()[0]
        self.assertEqual(schema.validate_record(r), [])
        return r

    def test_a_run_with_a_stall_is_flagged_and_still_valid(self):
        r = self.one(1.0, 1.5)
        self.assertGreaterEqual(r["watch_loop"]["stalls"], 1)
        self.assertGreaterEqual(r["watch_loop"]["max_gap_s"], 1.5)
        self.assertIn("watch loop stalled", r["notes"])
        self.assertTrue(r["valid"])
        self.assertEqual(r["outcome"], "ok")

    def test_a_run_without_one_records_the_gap_and_no_note(self):
        r = self.one(60.0, 0.0)
        self.assertEqual(r["watch_loop"]["stalls"], 0)
        self.assertEqual(r["watch_loop"]["stall_s"], 60.0)
        self.assertNotIn("watch loop stalled", r["notes"])


if __name__ == "__main__":
    unittest.main()
