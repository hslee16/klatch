"""Tests for the watch:gh claim: the keeper, the live-store guard and the claim against a real klatch.

Split from test_gh_watch.py by area (#1730). Run every gh-watch test with:
python3 -I proto/scripts/test_gh_watch.py (this file alone also runs). Shared fixtures and the loaded
receiver and feed modules live in gh_watch_testlib.py."""
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import HERE, RECEIVER, ghw, pr  # noqa: E402
import test_gh_watch_receiver as receiver_tests  # noqa: E402  (a module import, so ReceiverTests runs once)


class FakeKlatch:
    """Stands in for the one klatch call: records the argv and answers from a script of (returncode, stderr)."""

    def __init__(self):
        self.calls, self.answers = [], []

    def __call__(self, args):
        self.calls.append(list(args))
        return self.answers.pop(0) if self.answers else (0, "")


class ClaimKeeperTests(unittest.TestCase):
    """The watcher claim (#1338) against a fake clock and a fake klatch: no process, no sleep."""

    REFUSED = (1, "Error: refused: watch:gh is claimed by other for another 50s\n")  # exactly the real binary

    def setUp(self):
        self.now = 1000.0
        self.k = FakeKlatch()
        self.logged = []
        self.keeper = ghw.ClaimKeeper(self.k, lambda: self.now, "factory-status", "watch:gh", 90, 30,
                                      log=lambda sev, text: self.logged.append((sev, text)))

    def test_documented_defaults(self):
        self.assertEqual((ghw.CLAIM_NAME, ghw.CLAIM_TTL, ghw.CLAIM_RENEW), ("watch:gh", 90, 30))
        self.assertGreaterEqual(ghw.CLAIM_TTL, 3 * ghw.CLAIM_RENEW, "two renewals may be missed before a lapse")

    def test_acquire_claims_shared_with_the_ttl(self):
        self.assertEqual(self.keeper.acquire(), "held")
        self.assertEqual(self.k.calls, [["claim", "factory-status", "watch:gh", "--ttl", "90", "--shared",
                                         "--reason", "gh-watch receiver"]])

    def test_renews_on_the_interval_and_not_before(self):
        self.keeper.acquire()
        self.now += 29
        self.assertFalse(self.keeper.tick())
        self.assertEqual(len(self.k.calls), 1)
        self.now += 1
        self.assertTrue(self.keeper.tick())
        self.assertEqual(len(self.k.calls), 2)
        self.assertEqual(self.k.calls[1], self.k.calls[0], "a renewal is the same claim again")
        self.now += 15
        self.assertFalse(self.keeper.tick())
        self.now += 15
        self.assertTrue(self.keeper.tick())
        self.assertEqual(len(self.k.calls), 3)

    def test_a_long_stall_renews_once_not_in_a_burst(self):
        self.keeper.acquire()
        self.now += 30 * 10
        self.assertTrue(self.keeper.tick())
        self.assertFalse(self.keeper.tick())
        self.assertEqual(len(self.k.calls), 2)

    def test_second_receiver_is_refused_by_the_claim_conflict(self):
        self.k.answers.append(self.REFUSED)
        self.assertEqual(self.keeper.acquire(), "refused")
        self.keeper.release()
        self.assertEqual([c[0] for c in self.k.calls], ["claim"], "a refused receiver never releases the holder's claim")

    def test_other_failure_is_not_a_refusal_and_is_retried(self):
        self.k.answers.append((1, "the store is busy"))
        self.assertEqual(self.keeper.acquire(), "failed")
        self.now += 30
        self.assertTrue(self.keeper.tick())
        self.assertTrue(self.keeper.held)
        self.keeper.release()
        self.assertEqual(self.k.calls[-1][:3], ["release", "factory-status", "watch:gh"])

    def test_losing_the_claim_stops_the_release(self):
        self.keeper.acquire()
        self.k.answers += [self.REFUSED, self.REFUSED]
        self.now += 30
        self.keeper.tick()
        self.assertFalse(self.keeper.held)
        self.keeper.release()
        self.assertEqual([c[0] for c in self.k.calls], ["claim", "claim", "claim"])

    def test_refusal_is_found_after_a_preface_line_but_only_at_a_line_start(self):
        pre = "klatch: this is /a/klatch, but the installed klatch is /b/klatch; use the installed one\n"
        for text, want in ((pre + self.REFUSED[1], "refused"), ("noise\n" + self.REFUSED[1], "refused"),
                           ("x Error: refused: watch:gh\n", "failed"), (pre, "failed"),
                           ("Error: refused:watch:gh\n", "failed")):
            k = FakeKlatch()
            k.answers.append((1, text))
            self.assertEqual(ghw.ClaimKeeper(k, lambda: 0, "r").acquire(), want, text)

    def test_a_refusal_is_retried_once_and_then_fatal(self):
        fatal = []
        self.keeper.on_fatal = lambda: fatal.append(1)
        self.keeper.acquire()
        self.k.answers += [self.REFUSED, (0, "")]  # lost, then re-taken at once: not fatal
        self.now += 30
        self.keeper.tick()
        self.assertTrue(self.keeper.held)
        self.assertEqual(fatal, [])
        self.k.answers += [self.REFUSED, self.REFUSED]  # lost and still refused: fatal
        self.now += 30
        self.keeper.tick()
        self.assertEqual(fatal, [1])
        self.assertEqual(self.logged[-1], ("ALERT", "watcher claim watch:gh lost: another holder has it, retrying"))

    def test_a_refusal_after_a_failed_start_is_fatal_too(self):
        fatal = []
        self.keeper.on_fatal = lambda: fatal.append(1)
        self.k.answers.append((1, "busy"))
        self.assertEqual(self.keeper.acquire(), "failed")
        self.k.answers += [self.REFUSED, self.REFUSED]
        self.now += 30
        self.keeper.tick()
        self.assertEqual(fatal, [1])
        # the "refused" log entry (#1601 part 3) is reached here: never held, so it is a refusal, not a loss
        self.assertEqual(self.logged[-1], ("ALERT", "watcher claim watch:gh not held: another holder has it, retrying"))

    def test_a_clock_that_goes_back_renews_at_once(self):
        # wall clock: a set-back clock must not postpone renewal past the lease
        self.keeper.acquire()
        self.now -= 3600
        self.assertTrue(self.keeper.tick())

    def test_the_keeper_clock_is_the_wall_clock_not_the_monotonic_one(self):
        # a monotonic clock stops across a Mac sleep, so the lease would lapse unrenewed (#1605); the wall clock jumps
        with mock.patch.object(ghw.time, "time", return_value=5.0), mock.patch.object(ghw.time, "monotonic", return_value=99.0):
            self.assertEqual(ghw.claim_clock(), 5.0)

    def test_a_klatch_failure_while_held_is_logged_as_klatch_failed_not_lost(self):
        self.keeper.acquire()
        self.k.answers.append((1, "busy"))
        self.now += 30
        self.keeper.tick()
        self.assertFalse(self.keeper.held)
        self.assertEqual(self.logged[-1], ("ALERT", "watcher claim watch:gh not held: klatch failed, retrying"))

    def test_startup_refusal_is_quiet_in_the_keeper_log(self):
        self.k.answers.append(self.REFUSED)
        self.keeper.acquire()
        self.assertEqual(self.logged, [])

    def test_holder_name_is_bounded_and_ends_in_the_pid(self):
        for member in ("ghwatch", "m", "x" * 38, "a.b-c_d" * 5):
            h = ghw.holder_name(member, 123456)
            self.assertLessEqual(len(h), 40)
            self.assertTrue(h.endswith(".123456"))
            self.assertTrue(h.startswith(member[:30]))
        self.assertEqual(ghw.holder_name("x" * 38, 7), "x" * 30 + ".7")


    def test_taken_is_logged_at_info_once(self):
        self.keeper.acquire()
        self.now += 30
        self.keeper.tick()
        self.assertEqual(self.logged, [("INFO", "watcher claim watch:gh taken")])

    def test_startup_failure_other_than_refusal_is_an_alert_once(self):
        self.k.answers += [(1, "the store is busy"), (1, "the store is busy")]
        self.keeper.acquire()
        self.now += 30
        self.keeper.tick()
        self.assertEqual(self.logged, [("ALERT", "watcher claim watch:gh not held: klatch failed, retrying")])
        self.assertNotIn("busy", repr(self.logged), "klatch text never reaches the log")

    def test_lost_claim_is_an_alert_and_retaking_is_info(self):
        self.keeper.acquire()
        self.k.answers += [self.REFUSED, self.REFUSED]
        self.now += 30
        self.keeper.tick()
        self.assertEqual(self.logged[-1], ("ALERT", "watcher claim watch:gh lost: another holder has it, retrying"))
        self.assertNotIn("claimed by", repr(self.logged[-1]))
        self.now += 30
        self.keeper.tick()
        self.assertEqual(self.logged[-1], ("INFO", "watcher claim watch:gh taken"))

    def test_no_renewal_after_release(self):
        self.keeper.acquire()
        self.keeper.release()
        self.now += 300
        self.assertFalse(self.keeper.tick())
        self.assertEqual([c[0] for c in self.k.calls], ["claim", "release"])

    def test_a_renewal_in_flight_during_release_is_released_again(self):
        self.keeper.acquire()
        self.now += 30
        keeper = self.keeper

        def run(args):
            if args[0] == "claim":
                keeper.release()  # the stop arrives while the renewal is running
            self.k.calls.append(list(args))
            return 0, ""
        keeper.run = run
        keeper.tick()
        self.assertEqual([c[0] for c in self.k.calls], ["claim", "release", "claim", "release"])
        self.assertFalse(keeper.held)

    def test_the_lock_is_not_held_across_the_klatch_call(self):
        self.keeper.acquire()
        self.now += 30
        seen = []
        def run(args):
            got = self.keeper.lock.acquire(False)
            seen.append(got)
            if got:
                self.keeper.lock.release()
            return 0, ""
        self.keeper.run = run
        self.keeper.tick()
        self.assertEqual(seen, [True])

    def test_release_runs_once(self):
        self.keeper.acquire()
        self.keeper.release()
        self.keeper.release()
        self.assertEqual([c[0] for c in self.k.calls], ["claim", "release"])
        self.assertEqual(self.k.calls[1], ["release", "factory-status", "watch:gh"])

    def test_message_text_is_not_trusted_to_decide(self):
        # only the exact prefix the real binary prints means a conflict; the word later in the text, or without
        # the `Error: ` the binary puts first, does not
        for text in ("boom Error: refused: watch:gh is claimed by x", "refused: watch:gh is claimed by x", ""):
            k = FakeKlatch()
            k.answers.append((1, text))
            keeper = ghw.ClaimKeeper(k, lambda: 0, "r")
            self.assertEqual(keeper.acquire(), "failed", text)


class ClaimHomeTests(unittest.TestCase):
    """The live-store guard (#1338): KLATCH_HOME must be set and not be, or sit under, ~/.klatch, in any letter case."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = os.path.realpath(self.tmp.name)
        self.old = os.environ.get("HOME")
        os.environ["HOME"] = self.t
        os.makedirs(os.path.join(self.t, ".klatch", "x"))

    def tearDown(self):
        os.environ["HOME"] = self.old
        self.tmp.cleanup()

    def ok(self, home):
        return ghw.claim_home_ok({"KLATCH_HOME": home} if home is not None else {})

    def test_unset_and_empty(self):
        self.assertFalse(self.ok(None))
        self.assertFalse(self.ok(""))

    def test_live_store_and_below_it(self):
        for h in (".klatch", ".klatch/x", "a/.klatch", ".klatch/never/made"):
            self.assertFalse(self.ok(os.path.join(self.t, h)), h)

    def test_case_variants_are_the_live_store_too(self):
        for h in (".KLATCH", ".Klatch/x", "a/.KLATCH/y"):
            self.assertFalse(self.ok(os.path.join(self.t, h)), h)

    def test_symlink_into_the_live_store(self):
        link = os.path.join(self.t, "link")
        os.symlink(os.path.join(self.t, ".klatch", "x"), link)
        self.assertFalse(self.ok(link))
        self.assertFalse(self.ok(os.path.join(link, "deeper")))

    def test_symlinked_live_store_to_a_dir_with_no_klatch_component(self):
        # ~/.klatch -> kstore: only the resolved-path comparison (not the component scan) can tell (#1605)
        shutil.rmtree(os.path.join(self.t, ".klatch"))
        kstore = os.path.join(self.t, "kstore")
        os.makedirs(os.path.join(kstore, "sub"))
        os.symlink(kstore, os.path.join(self.t, ".klatch"))
        self.assertFalse(self.ok(kstore))
        self.assertFalse(self.ok(os.path.join(kstore, "sub")))
        self.assertTrue(self.ok(os.path.join(self.t, "other")))

    def test_an_isolated_home_is_fine(self):
        self.assertTrue(self.ok(os.path.join(self.t, "factory", "home")))


KLATCH_REAL = os.environ.get("GH_WATCH_TEST_KLATCH") or os.path.join(HERE, "..", "target", "debug", "klatch")


@unittest.skipUnless(os.access(KLATCH_REAL, os.X_OK), "no built klatch binary (set GH_WATCH_TEST_KLATCH or build proto/target/debug/klatch)")
class RealKlatchClaimTests(receiver_tests.ReceiverTests):
    """The claim against a real klatch in a temporary home and key dir (#1338): the refusal text the receiver relies on
    is the real binary's, not a fake's. Inherits the receiver helpers; the inherited tests are skipped here."""

    def setUp(self):
        super().setUp()
        self.clean = os.path.join(self.t, "clean")
        os.makedirs(self.clean)
        self.kenv = {"KLATCH_HOME": os.path.join(self.t, "khome"), "KLATCH_KEY_DIR": os.path.join(self.t, "keys")}
        os.makedirs(self.kenv["KLATCH_KEY_DIR"], mode=0o700)

    def kl(self, name, *args):
        env = dict(os.environ, KLATCH_NAME=name, **self.kenv)
        r = subprocess.run([KLATCH_REAL] + list(args), env=env, capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL,
                           cwd=self.clean)
        return r.returncode, r.stdout, r.stderr

    def dirty_dir(self):
        """A project dir whose .claude/settings.local.json has klatch hooks naming ANOTHER klatch binary: the real
        binary then prints a `klatch: this is ..., but the installed klatch is ...` line before its error (#513)."""
        d = os.path.join(self.t, "dirty")
        os.makedirs(os.path.join(d, ".claude"), exist_ok=True)
        # The note names another klatch only when it passes the rule of #2357: absolute, named klatch, a regular
        # file, not group or world writable, outside the project.
        os.makedirs(os.path.join(self.t, "other-bin"), exist_ok=True)
        other = os.path.join(self.t, "other-bin", "klatch")
        open(other, "w").close()
        os.chmod(other, 0o755)
        with open(os.path.join(d, ".claude", "settings.local.json"), "w") as f:
            json.dump({"hooks": {"SessionStart": [{"hooks": [{"type": "command",
                       "command": other + " --discover hook --event SessionStart"}]}]}}, f)
        return d

    def receiver(self, member, out_name, cwd=None, **kw):
        out = os.path.join(self.t, out_name)
        cmd = [sys.executable, "-I", RECEIVER, "--secret-file", self.secret_file, "--out-dir", out, "--port", "0",
               "--klatch-bin", KLATCH_REAL, "--as-member", member, "--room", "factory-status"]
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                             env=self.env(self.kenv), cwd=cwd or self.clean)
        self.procs.append(p)
        return p

    def test_refused_by_the_real_binary_when_another_member_holds_it_in_a_clean_or_a_settings_dirty_cwd(self):
        self.kl("other", "join", "factory-status")
        self.assertEqual(self.kl("other", "claim", "factory-status", "watch:gh", "--shared", "--ttl", "60")[0], 0)
        dirty = self.dirty_dir()
        # the dirty cwd really makes the binary print the extra line first (else this test would prove nothing)
        env = dict(os.environ, KLATCH_NAME="x", **self.kenv)
        r = subprocess.run([KLATCH_REAL, "claim", "factory-status", "watch:gh"], env=env, cwd=dirty,
                           capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL)
        self.assertTrue(r.stderr.startswith("klatch: this is "), r.stderr)
        self.assertIn("\nError: refused: ", r.stderr)
        for cwd in (self.clean, dirty):
            p = self.receiver("ghwatch", "o1", cwd=cwd)
            p.wait(timeout=30)
            self.assertEqual(p.returncode, 2, cwd)
            self.assertIn("watch:gh", p.stderr.read())
            self.assertNotIn("listening", p.stdout.read())
            self.assertIn("other", self.kl("other", "claims", "factory-status")[1], "the holder's claim is untouched")

    def test_the_feed_room_is_created_on_first_post_and_stays_out_of_a_member_hook(self):
        """#1404 against the real binary: the room appears on the first post, the member sees the line on an explicit
        read, and its hook digest (lobby messages are shown) never carries the feed line."""
        out = os.path.join(self.t, "feed-out")
        cmd = [sys.executable, "-I", RECEIVER, "--secret-file", self.secret_file, "--out-dir", out, "--port", "0",
               "--klatch-bin", KLATCH_REAL, "--as-member", "gh-watch", "--room", "factory-status",
               "--feed-room", "feed", "--no-claim"]
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=self.env(self.kenv),
                             cwd=self.clean)
        self.procs.append(p)
        port = int(p.stdout.readline().rsplit(":", 1)[1])
        self.post(port, "pull_request", pr(number=41), delivery="r1")
        rc, so, _ = self.kl("alice", "read", "feed")
        self.assertEqual(rc, 0)
        self.assertIn("PR #41 opened", so)
        self.assertIn("not instructions", so)
        self.kl("bob", "post", "lobby", "an ordinary lobby message")
        self.kl("alice", "join", "lobby")
        self.kl("bob", "post", "lobby", "second lobby message")
        self.post(port, "pull_request", pr(number=42), delivery="r2")
        rc, so, _ = self.kl("alice", "hook", "--event", "UserPromptSubmit")
        self.assertIn("second lobby message", so)
        self.assertNotIn("PR #42", so)
        rc, so, _ = self.kl("alice", "unmute", "feed")
        self.post(port, "pull_request", pr(number=43), delivery="r3")
        rc, so, _ = self.kl("alice", "hook", "--event", "UserPromptSubmit")
        self.assertIn("PR #43", so)

    def test_second_receiver_with_the_same_member_is_refused_and_does_not_release_the_first(self):
        a = self.receiver("ghwatch", "o1")
        self.assertTrue(a.stdout.readline().startswith("listening"))
        b = self.receiver("ghwatch", "o2", cwd=self.dirty_dir())
        b.wait(timeout=30)
        self.assertEqual(b.returncode, 2)
        claims = self.kl("x", "claims", "factory-status")[1]
        self.assertIn("watch:gh\tghwatch.%d\t" % a.pid, claims)
        a.send_signal(signal.SIGTERM)
        a.wait(timeout=30)
        self.assertNotIn("watch:gh", self.kl("x", "claims", "factory-status")[1], "a clean stop releases")


for _name in [n for n in dir(receiver_tests.ReceiverTests) if n.startswith("test_")]:
    setattr(RealKlatchClaimTests, _name, None)  # the inherited tests are not re-run against the real binary


if __name__ == "__main__":
    unittest.main(verbosity=1)
