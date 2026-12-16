"""Tests for the receiver process: HTTP, signature checks, log and state.

Split from test_gh_watch.py by area (#1730). Run every gh-watch test with:
python3 -I proto/scripts/test_gh_watch.py (this file alone also runs). Shared fixtures and the loaded
receiver and feed modules live in gh_watch_testlib.py."""
import hashlib
import hmac
import json
import os
import select
import signal
import stat
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import RECEIVER, LAUNCHER, SECRET, ghw, guard, pr, check_run, workflow_run, push, issue  # noqa: E402


class ReceiverTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = self.tmp.name
        self.secret_file = os.path.join(self.t, "secret")
        self.write_secret(0o600)
        self.out = os.path.join(self.t, "out")
        self.procs = []

    def tearDown(self):
        for p in self.procs:
            try:
                os.kill(p.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            p.wait(timeout=10)
            p.stdout.close()
            p.stderr.close()
        self.tmp.cleanup()

    def env(self, extra=None):
        """PATH, HOME and a temporary KLATCH_HOME (the claim refuses to start without one that is not the live store)."""
        e = {"PATH": "/usr/bin:/bin", "HOME": self.t, "KLATCH_HOME": os.path.join(self.t, "khome")}
        if extra is not None:
            e.update(extra)
            e = {k: v for k, v in e.items() if v is not None}
        return e

    def write_secret(self, mode):
        with open(self.secret_file, "wb") as f:
            f.write(SECRET + b"\n")
        os.chmod(self.secret_file, mode)

    def start(self, *extra, bind=None, expect_ready=True, env=None):
        cmd = [sys.executable, "-I", RECEIVER, "--secret-file", self.secret_file, "--out-dir", self.out,
               "--port", "0"] + (["--bind", bind] if bind else []) + list(extra)
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                             env=self.env(env))
        guard(p.pid)
        self.procs.append(p)
        if not expect_ready:
            return p, None
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            r, _, _ = select.select([p.stdout], [], [], 0.2)
            if r:
                line = p.stdout.readline()
                if line.startswith("listening 127.0.0.1:"):
                    return p, int(line.rsplit(":", 1)[1])
                break
            if p.poll() is not None:
                break
        self.fail("receiver not ready: " + (p.stderr.read() if p.poll() is not None else "timeout"))

    def post(self, port, event, payload, delivery="d1", sig="auto", raw=None, secret=SECRET):
        body = raw if raw is not None else json.dumps(payload).encode()
        h = {"X-GitHub-Event": event, "X-GitHub-Delivery": delivery, "Content-Type": "application/json"}
        if sig == "auto":
            h["X-Hub-Signature-256"] = "sha256=" + hmac.new(secret, body, hashlib.sha256).hexdigest()
        elif sig is not None:
            h["X-Hub-Signature-256"] = sig
        req = urllib.request.Request("http://127.0.0.1:%d/hook" % port, data=body, headers=h, method="POST")
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                return r.status, r.read().decode()
        except urllib.error.HTTPError as e:
            with e:
                return e.code, e.read().decode()

    def log(self):
        path = os.path.join(self.out, "gh-watch.log")
        if not os.path.exists(path):
            return []
        with open(path, encoding="utf-8") as f:
            return f.read().splitlines()

    def test_signed_pull_request_is_logged_one_line(self):
        _, port = self.start()
        code, _ = self.post(port, "pull_request", pr())
        self.assertEqual(code, 200)
        lines = self.log()
        self.assertEqual(len(lines), 1)
        self.assertIn("INFO", lines[0])
        self.assertIn("PR #7 opened", lines[0])

    def test_each_fixture_event_over_http(self):
        _, port = self.start()
        cases = [("pull_request", pr(action="synchronize"), "INFO"),
                 ("pull_request", pr(7, "closed", state="closed", merged=True), "INFO"),
                 ("pull_request", pr(7, "ready_for_review"), "INFO"),
                 ("check_run", check_run(), "ALERT"),
                 ("workflow_run", workflow_run(), "ALERT"),
                 ("workflow_run", workflow_run(branch="alee/x", prs=[7]), "ALERT"),
                 ("push", push(), "INFO"),
                 ("issues", issue(), "INFO")]
        for i, (ev, pl, sev) in enumerate(cases):
            self.assertEqual(self.post(port, ev, pl, delivery="e%d" % i)[0], 200)
        got = [l.split()[1] for l in self.log()]
        self.assertEqual(got, [c[2] for c in cases])

    def test_bad_signature_refused(self):
        _, port = self.start()
        code, _ = self.post(port, "pull_request", pr(), secret=b"wrong")
        self.assertEqual(code, 401)
        self.assertEqual(self.log(), [])

    def test_missing_signature_refused(self):
        _, port = self.start()
        code, _ = self.post(port, "pull_request", pr(), sig=None)
        self.assertEqual(code, 401)
        code, _ = self.post(port, "pull_request", pr(), sig="sha1=abcd")
        self.assertEqual(code, 401)
        self.assertEqual(self.log(), [])

    def test_oversized_body_refused(self):
        _, port = self.start("--max-body", "2048")
        big = json.dumps({"pad": "x" * 5000}).encode()
        code, _ = self.post(port, "push", None, raw=big)
        self.assertEqual(code, 413)
        self.assertEqual(self.log(), [])

    def test_body_of_exactly_max_body_accepted_and_one_more_refused(self):
        _, port = self.start("--max-body", "2048")
        head = b'{"zen": "'
        exact = head + b"x" * (2048 - len(head) - 2) + b'"}'
        self.assertEqual(self.post(port, "ping", None, raw=exact, delivery="m1")[0], 200)
        over = head + b"x" * (2049 - len(head) - 2) + b'"}'
        self.assertEqual(self.post(port, "ping", None, raw=over, delivery="m2"), (413, "body too large\n"))

    def test_delivery_id_is_at_most_64_characters(self):
        _, port = self.start()
        self.assertEqual(self.post(port, "push", push(), delivery="a" * 64)[0], 200)
        self.assertEqual(self.post(port, "push", push(), delivery="b" * 65), (400, "bad headers\n"))
        self.assertEqual(len(self.log()), 1)

    def test_post_min_alert_posts_alerts_only_and_no_klatch_posts_nothing(self):
        posted = []
        sink = ghw.Sink(os.path.join(self.t, "o"), "/bin/klatch", "m", "r", "ALERT")
        sink.post = posted.append
        sink.emit("INFO", "an info note")
        sink.emit("ALERT", "an alert note")
        self.assertEqual(posted, ["ALERT an alert note"])
        quiet = ghw.Sink(os.path.join(self.t, "q"), None, None, None, "INFO")
        quiet.post = posted.append
        quiet.emit("ALERT", "not posted")
        self.assertEqual(posted, ["ALERT an alert note"])
        with open(os.path.join(self.t, "o", "gh-watch.log"), encoding="utf-8") as f:
            self.assertEqual([l.split(" ", 1)[1] for l in f.read().splitlines()],
                             ["INFO an info note", "ALERT an alert note"])

    def test_duplicate_delivery_ignored(self):
        _, port = self.start()
        self.assertEqual(self.post(port, "pull_request", pr(), delivery="same")[0], 200)
        code, text = self.post(port, "pull_request", pr(), delivery="same")
        self.assertEqual(code, 200)
        self.assertIn("duplicate", text)
        self.assertEqual(len(self.log()), 1)

    def test_bad_signature_does_not_burn_the_delivery_id(self):
        _, port = self.start()
        self.assertEqual(self.post(port, "pull_request", pr(), delivery="x", secret=b"wrong")[0], 401)
        self.assertEqual(self.post(port, "pull_request", pr(), delivery="x")[0], 200)
        self.assertEqual(len(self.log()), 1)

    def test_unknown_event_ignored(self):
        _, port = self.start()
        code, text = self.post(port, "star", {"action": "created"})
        self.assertEqual(code, 200)
        self.assertIn("ignored", text)
        self.assertEqual(self.log(), [])

    def test_unsigned_unknown_event_still_refused(self):
        _, port = self.start()
        self.assertEqual(self.post(port, "star", {}, sig=None)[0], 401)

    def test_non_loopback_bind_refused(self):
        for addr in ("0.0.0.0", "192.168.1.5", "::", "localhost.example.com"):
            p, _ = self.start(bind=addr, expect_ready=False)
            try:
                p.wait(timeout=15)
            except subprocess.TimeoutExpired:
                self.fail("receiver stayed up on " + addr)
            self.assertNotEqual(p.returncode, 0)
            self.assertIn("loopback", p.stderr.read())

    def test_world_or_group_readable_secret_refused(self):
        for mode in (0o644, 0o640, 0o604, 0o660):
            self.write_secret(mode)
            p, _ = self.start(expect_ready=False)
            p.wait(timeout=15)
            self.assertNotEqual(p.returncode, 0, oct(mode))
            self.assertIn("0600", p.stderr.read())

    def test_missing_or_empty_secret_refused(self):
        os.remove(self.secret_file)
        p, _ = self.start(expect_ready=False)
        p.wait(timeout=15)
        self.assertNotEqual(p.returncode, 0)
        with open(self.secret_file, "w"):
            pass
        os.chmod(self.secret_file, 0o600)
        p, _ = self.start(expect_ready=False)
        p.wait(timeout=15)
        self.assertNotEqual(p.returncode, 0)

    def test_control_characters_never_reach_the_log(self):
        _, port = self.start()
        self.post(port, "pull_request", pr(title="a\x1b[2J\r\nALERT forged line\x07"))
        lines = self.log()
        self.assertEqual(len(lines), 1)
        with open(os.path.join(self.out, "gh-watch.log"), "rb") as f:
            raw = f.read()
        self.assertNotIn(b"\x1b", raw)
        self.assertNotIn(b"\x07", raw)
        self.assertNotIn(b"\r", raw)

    def test_other_path_and_method_refused(self):
        _, port = self.start()
        req = urllib.request.Request("http://127.0.0.1:%d/other" % port, data=b"{}", method="POST")
        for r, want in ((req, 404), ("http://127.0.0.1:%d/hook" % port, 405)):
            with self.assertRaises(urllib.error.HTTPError) as cm:
                urllib.request.urlopen(r, timeout=10)
            self.assertEqual(cm.exception.code, want)
            cm.exception.close()

    def test_post_to_klatch_room_with_a_fake_binary(self):
        rec = os.path.join(self.t, "calls")
        fake = os.path.join(self.t, "klatch")
        with open(fake, "w") as f:
            f.write('#!/bin/sh\nprintf "%%s|%%s|%%s|%%s\\n" "$KLATCH_NAME" "$1" "$2" "$3" >> "%s"\n' % rec)
        os.chmod(fake, 0o755)
        _, port = self.start("--klatch-bin", fake, "--as-member", "ghwatch", "--room", "factory-status")
        self.post(port, "check_run", check_run(), delivery="k1")
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and not os.path.exists(rec):
            time.sleep(0.05)  # bounded poll, in the test process only
        with open(rec) as f:
            call = [c for c in (l.split("|") for l in f.read().splitlines()) if c[1] == "post"][0]
        self.assertEqual(call[:3], ["ghwatch", "post", "factory-status"])
        self.assertIn("ALERT", call[3])

    def test_klatch_post_failure_does_not_stop_the_log(self):
        _, port = self.start("--klatch-bin", "/nonexistent/klatch", "--as-member", "m", "--room", "r")
        self.assertEqual(self.post(port, "check_run", check_run())[0], 200)
        self.assertEqual(len([l for l in self.log() if "watcher claim" not in l and "post to the room failed" not in l]), 1)

    # --- a refused post is logged, kept and retried, and the receiver's own state says when one last worked (#1337) ---

    def flaky_klatch(self, fail_with="credential has ended"):
        """A fake klatch that refuses every post while the file `fail` exists, and records each post that works."""
        rec = os.path.join(self.t, "posted")
        flag = os.path.join(self.t, "fail")
        fake = os.path.join(self.t, "klatch-flaky")
        with open(fake, "w") as f:
            f.write('#!/bin/sh\nif [ -e "%s" ]; then echo "%s" >&2; exit 1; fi\n'
                    'if [ "$1" = post ]; then printf "%%s\\n" "$3" >> "%s"; fi\n' % (flag, fail_with, rec))
        os.chmod(fake, 0o755)
        return fake, rec, flag

    def post_state(self):
        with open(os.path.join(self.out, "post-state.json"), encoding="utf-8") as f:
            return json.load(f)

    def wait_log(self, needle):
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            hits = [l for l in self.log() if needle in l]
            if hits:
                return hits
            time.sleep(0.05)  # bounded poll, in the test process only
        self.fail("no log line with %r in %r" % (needle, self.log()))

    def test_a_refused_room_post_is_logged_as_an_alert_with_the_reason(self):
        fake, _, flag = self.flaky_klatch()
        open(flag, "w").close()
        _, port = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", "--no-claim")
        self.assertEqual(self.post(port, "check_run", check_run(), delivery="f1")[0], 200)
        hit = self.wait_log("post to the room failed")
        self.assertIn("ALERT", hit[0])
        self.assertIn("credential has ended", hit[0])
        state = self.post_state()
        self.assertEqual(state["fails"], 1)
        self.assertIsNone(state["last_ok"])

    def test_a_refused_room_post_is_kept_and_sent_with_the_next_note(self):
        fake, rec, flag = self.flaky_klatch()
        open(flag, "w").close()
        _, port = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", "--no-claim")
        self.post(port, "check_run", check_run(name="first"), delivery="f1")
        self.wait_log("post to the room failed")
        os.unlink(flag)
        self.post(port, "check_run", check_run(name="second"), delivery="f2")
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and not (os.path.exists(rec) and len(open(rec).read().splitlines()) >= 2):
            time.sleep(0.05)
        with open(rec) as f:
            lines = f.read().splitlines()
        self.assertEqual(len(lines), 2, lines)
        self.assertTrue(all("main is red" in l for l in lines), lines)  # the refused note and the new one
        state = self.post_state()
        self.assertEqual(state["fails"], 0)
        self.assertIsNotNone(state["last_ok"])
        self.wait_log("post to the room works again")

    def test_a_working_room_post_records_its_time_and_logs_no_alert(self):
        fake, _, _ = self.flaky_klatch()
        _, port = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", "--no-claim")
        self.post(port, "check_run", check_run(), delivery="f1")
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline and not os.path.exists(os.path.join(self.out, "post-state.json")):
            time.sleep(0.05)
        self.assertIsNotNone(self.post_state()["last_ok"])
        self.assertFalse([l for l in self.log() if "post to the room failed" in l])

    def test_unsent_notes_are_bounded(self):
        fake, _, flag = self.flaky_klatch()
        open(flag, "w").close()
        _, port = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", "--no-claim")
        for i in range(40):
            self.post(port, "check_run", check_run(name="c%d" % i), delivery="b%d" % i)
        self.assertLessEqual(self.post_state()["unsent"], 32)

    def test_klatch_bin_needs_member_and_room(self):
        p, _ = self.start("--klatch-bin", "/bin/true", expect_ready=False)
        p.wait(timeout=15)
        self.assertNotEqual(p.returncode, 0)

    # --- the watcher claim (#1338), through a fake klatch binary ---------------------------------------------------
    def fake_klatch(self, refuse=False):
        """A klatch that records `NAME|args` per call; `claim` answers `refused:` while the file `refuse` exists."""
        self.calls_file = os.path.join(self.t, "calls")
        self.refuse_file = os.path.join(self.t, "refuse")
        if refuse:
            open(self.refuse_file, "w").close()
        fake = os.path.join(self.t, "klatch")
        with open(fake, "w") as f:
            f.write('#!/bin/sh\nprintf "%%s|%%s\\n" "$KLATCH_NAME" "$*" >> "%s"\n'
                    'if [ "$1" = claim ] && [ -e "%s" ]; then echo "klatch: this is /a/klatch, but the installed klatch is /b/klatch; use the installed one" >&2; echo "Error: refused: watch:gh is claimed by o for another 5s" >&2;'
                    ' exit 1; fi\n' % (self.calls_file, self.refuse_file))
        os.chmod(fake, 0o755)
        return fake

    def holders(self):
        with open(self.calls_file) as f:
            return [l.split("|", 1)[0] for l in f.read().splitlines()]

    def klatch_calls(self):
        if not os.path.exists(self.calls_file):
            return []
        with open(self.calls_file) as f:
            return [l.split("|", 1)[1] for l in f.read().splitlines()]

    @staticmethod
    def _group_alive(pgid):
        try:
            os.killpg(pgid, 0)
            return True
        except OSError:
            return False

    def wait_for(self, pred, what):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if pred():
                return
            time.sleep(0.05)  # bounded poll, in the test process only
        self.fail("timed out waiting for " + what)

    def test_claim_taken_renewed_and_released_on_clean_stop(self):
        fake = self.fake_klatch()
        p, _ = self.start("--klatch-bin", fake, "--as-member", "ghwatch", "--room", "factory-status",
                          "--claim-ttl", "6", "--claim-renew", "1")
        self.wait_for(lambda: len([c for c in self.klatch_calls() if c.startswith("claim")]) >= 3, "renewals")
        first = self.klatch_calls()[0]
        self.assertEqual(first, "claim factory-status watch:gh --ttl 6 --shared --reason gh-watch receiver")
        self.assertEqual(self.holders()[0], "ghwatch.%d" % p.pid, "each receiver holds the claim under its own pid")
        self.assertTrue(any("INFO watcher claim watch:gh taken" in l for l in self.log()))
        p.send_signal(signal.SIGTERM)
        p.wait(timeout=15)
        self.assertEqual(p.returncode, 0)
        self.assertEqual(self.klatch_calls()[-1], "release factory-status watch:gh")

    def test_losing_the_claim_at_run_time_logs_the_stop_as_an_alert(self):
        fake = self.fake_klatch()
        p, _ = self.start("--klatch-bin", fake, "--as-member", "ghwatch", "--room", "factory-status",
                          "--claim-ttl", "6", "--claim-renew", "1")
        self.wait_for(lambda: len(self.klatch_calls()) >= 2, "a renewal")
        open(self.refuse_file, "w").close()
        p.wait(timeout=20)
        self.assertEqual(p.returncode, 2)
        self.assertTrue(any(" ALERT " in l and "watcher claim watch:gh lost" in l and "stopping" in l
                            for l in self.log()), self.log())

    def test_second_receiver_refused_by_the_claim(self):
        fake = self.fake_klatch(refuse=True)
        p, _ = self.start("--klatch-bin", fake, "--as-member", "ghwatch", "--room", "r", expect_ready=False)
        p.wait(timeout=15)
        self.assertEqual(p.returncode, 2)
        self.assertIn("watch:gh", p.stderr.read())
        self.assertNotIn("listening", p.stdout.read())
        self.assertEqual([c.split()[0] for c in self.klatch_calls()], ["claim"], "no release of the holder's claim")

    def test_kill_9_leaves_the_claim_to_lapse(self):
        fake = self.fake_klatch()
        p, _ = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r")
        self.wait_for(lambda: self.klatch_calls(), "the first claim")
        p.kill()
        p.wait(timeout=15)
        self.assertNotIn("release", [c.split()[0] for c in self.klatch_calls()])

    def test_no_claim_flag_and_no_klatch_means_no_claim(self):
        fake = self.fake_klatch()
        p, _ = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", "--no-claim")
        p.send_signal(signal.SIGTERM)
        p.wait(timeout=15)
        self.assertEqual(self.klatch_calls(), [])
        p2, _ = self.start()
        p2.send_signal(signal.SIGTERM)
        p2.wait(timeout=15)

    def test_renew_must_be_shorter_than_ttl(self):
        p, _ = self.start("--klatch-bin", "/bin/true", "--as-member", "m", "--room", "r", "--claim-ttl", "10",
                          "--claim-renew", "10", expect_ready=False)
        p.wait(timeout=15)
        self.assertEqual(p.returncode, 2)

    def test_claim_failure_other_than_refusal_keeps_the_log_working(self):
        _, port = self.start("--klatch-bin", "/nonexistent/klatch", "--as-member", "m", "--room", "r")
        self.assertEqual(self.post(port, "push", push())[0], 200)
        self.assertEqual(len([l for l in self.log() if "watcher claim" not in l and "post to the room failed" not in l]), 1)

    def test_launcher_sigterm_reaches_the_receiver_which_releases(self):
        fake = self.fake_klatch()
        p = subprocess.Popen([LAUNCHER, "serve", "--out-dir", self.out, "--secret-file", self.secret_file,
                              "--port", "0", "--klatch-bin", fake, "--as-member", "m", "--room", "r"],
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=self.env(),
                             start_new_session=True)
        guard(-p.pid)  # the launcher and its receiver child
        self.procs.append(p)
        # a failed assertion must not leave the receiver child behind: kill the whole process group
        self.addCleanup(lambda: os.killpg(p.pid, signal.SIGKILL) if self._group_alive(p.pid) else None)
        self.wait_for(lambda: self.klatch_calls(), "the first claim")
        p.send_signal(signal.SIGTERM)
        p.wait(timeout=15)
        self.assertEqual(self.klatch_calls()[-1], "release r watch:gh")

    def test_sighup_also_releases(self):
        fake = self.fake_klatch()
        p, _ = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r")
        self.wait_for(lambda: self.klatch_calls(), "the first claim")
        p.send_signal(signal.SIGHUP)
        p.wait(timeout=15)
        self.assertEqual(self.klatch_calls()[-1], "release r watch:gh")

    def test_stop_during_the_first_claim_still_releases(self):
        fake = self.fake_klatch()
        with open(fake, "a") as f:
            f.write('sleep 2\n')  # the claim is slow; the stop arrives while it runs
        p, _ = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", expect_ready=False)
        self.wait_for(lambda: self.klatch_calls(), "the claim to start")
        p.send_signal(signal.SIGTERM)
        p.wait(timeout=20)
        self.assertEqual(self.klatch_calls()[-1], "release r watch:gh")
        self.assertNotIn("listening", p.stdout.read(), "a stop during the first claim never announces listening")

    def test_refuses_to_start_when_klatch_home_is_unset_or_live(self):
        fake = self.fake_klatch()
        os.makedirs(os.path.join(self.t, ".klatch", "x"))
        os.symlink(os.path.join(self.t, ".klatch", "x"), os.path.join(self.t, "link"))
        for home in (None, os.path.join(self.t, ".klatch"), os.path.join(self.t, ".klatch", "x"),
                     os.path.join(self.t, "a", ".klatch"), os.path.join(self.t, ".KLATCH"),
                     os.path.join(self.t, "link")):
            for extra in ((), ("--no-claim",)):  # posting alone would reach the live store too
                p, _ = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", *extra,
                                  env={"KLATCH_HOME": home}, expect_ready=False)
                p.wait(timeout=15)
                self.assertEqual(p.returncode, 2, (home, extra))
                err = p.stderr.read()
                self.assertIn("KLATCH_HOME", err)
                self.assertNotIn("listening", p.stdout.read())
                self.assertEqual(self.klatch_calls(), [], "klatch is never run")

    def test_klatch_home_is_not_needed_without_klatch_bin(self):
        p, port = self.start(env={"KLATCH_HOME": None})
        self.assertEqual(self.post(port, "push", push())[0], 200)

    def test_a_later_refusal_stops_the_receiver_with_exit_2_and_no_release(self):
        fake = self.fake_klatch()
        p, _ = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", "--claim-ttl", "6",
                          "--claim-renew", "1")
        self.wait_for(lambda: self.klatch_calls(), "the first claim")
        open(self.refuse_file, "w").close()  # another receiver took it
        p.wait(timeout=20)
        self.assertEqual(p.returncode, 2)
        self.assertNotIn("release", [c.split()[0] for c in self.klatch_calls()])
        self.assertTrue(any("ALERT watcher claim watch:gh lost" in l for l in self.log()))
        self.assertIn("watch:gh", p.stderr.read())

    def test_sigint_during_the_first_claim_releases_and_prints_no_listening(self):
        fake = self.fake_klatch()
        with open(fake, "a") as f:
            f.write('sleep 2\n')
        p, _ = self.start("--klatch-bin", fake, "--as-member", "m", "--room", "r", expect_ready=False)
        self.wait_for(lambda: self.klatch_calls(), "the claim to start")
        p.send_signal(signal.SIGINT)
        p.wait(timeout=20)
        self.assertEqual(p.returncode, 0)
        self.assertNotIn("Traceback", p.stderr.read())
        self.assertNotIn("listening", p.stdout.read())
        self.assertEqual(self.klatch_calls()[-1], "release r watch:gh")

    def test_claim_failure_and_missing_binary_reach_the_log(self):
        p, port = self.start("--klatch-bin", "/nonexistent/klatch", "--as-member", "m", "--room", "r")
        self.wait_for(lambda: any("ALERT watcher claim watch:gh not held" in l for l in self.log()), "the alert")
        self.assertEqual(self.post(port, "push", push())[0], 200)

    def test_renew_zero_is_refused(self):
        p, _ = self.start("--klatch-bin", "/bin/true", "--as-member", "m", "--room", "r", "--claim-renew", "0",
                          expect_ready=False)
        p.wait(timeout=15)
        self.assertEqual(p.returncode, 2)

    def test_klatch_call_has_a_timeout_and_no_stdin(self):
        seen = {}

        class R:
            returncode, stderr = 0, b""

        def fake_run(cmd, **kw):
            seen.update(kw)
            return R()
        real = ghw.subprocess.run
        ghw.subprocess.run = fake_run
        try:
            sink = ghw.Sink(os.path.join(self.t, "o"), "/bin/klatch", "m", "r", "INFO")
            self.assertEqual(sink.klatch(["claim", "r", "watch:gh"]), (0, ""))
        finally:
            ghw.subprocess.run = real
        self.assertEqual(seen["timeout"], 15)
        self.assertIs(seen["stdin"], ghw.subprocess.DEVNULL)

    def test_log_is_flushed_per_line(self):
        _, port = self.start()
        self.post(port, "push", push())
        # read while the receiver is still running: the line must already be on disk
        self.assertEqual(len(self.log()), 1)
        self.assertTrue(stat.S_IMODE(os.stat(self.out).st_mode) & 0o077 == 0, "out dir should be private")

    def drafts_file(self):
        return os.path.join(self.out, "drafts.json")

    def stop_hard(self, proc):
        proc.send_signal(signal.SIGTERM)
        proc.wait(timeout=10)

    def alerts(self):
        return [ln for ln in self.log() if "ALERT" in ln]

    def test_draft_memory_survives_a_restart(self):
        proc, port = self.start()
        self.post(port, "pull_request", pr(number=9, draft=True))
        self.post(port, "check_run", check_run(branch="alee/x", prs=[9]), delivery="d2")
        self.assertEqual(self.alerts(), [], "a draft's failed check is no alert")
        self.stop_hard(proc)
        _, port = self.start()
        self.post(port, "check_run", check_run(branch="alee/x", prs=[9]), delivery="d3")
        self.assertEqual(self.alerts(), [], "the draft is remembered after the restart")
        # a PR marked ready is no longer a draft
        self.post(port, "pull_request", pr(number=9, action="ready_for_review"), delivery="d4")
        self.post(port, "check_run", check_run(branch="alee/x", prs=[9]), delivery="d5")
        self.assertEqual(len(self.alerts()), 1)

    def test_draft_file_is_private_and_atomic(self):
        _, port = self.start()
        self.post(port, "pull_request", pr(number=9, draft=True))
        self.assertEqual(stat.S_IMODE(os.stat(self.drafts_file()).st_mode), 0o600)
        with open(self.drafts_file(), encoding="utf-8") as f:
            self.assertEqual(json.load(f), {"drafts": [9]})
        self.assertEqual([n for n in os.listdir(self.out) if n.startswith("drafts.json.")], [], "no temp file left")

    def test_missing_or_corrupt_draft_file_is_tolerated(self):
        cases = ((None, 1), ("not json{", 1), ('{"drafts": "x"}', 1), ("[]", 1),
                 ('{"drafts": [true, "a", 1.5, null]}', 1), ('{"drafts": [5, "a"]}', 0))
        for content, want_alerts in cases:
            os.makedirs(self.out, mode=0o700, exist_ok=True)
            if content is not None:
                with open(self.drafts_file(), "w", encoding="utf-8") as f:
                    f.write(content)
            proc, port = self.start()
            self.assertEqual(self.post(port, "pull_request", pr(number=3))[0], 200)
            self.post(port, "check_run", check_run(branch="alee/x", prs=[5]), delivery="d9")
            self.assertEqual(len(self.alerts()), want_alerts, content)
            self.stop_hard(proc)
            for name in ("drafts.json", "gh-watch.log"):
                if os.path.exists(os.path.join(self.out, name)):
                    os.unlink(os.path.join(self.out, name))

    # The required check list (#1333, limit 2): required-checks.txt in the out dir, read at start.

    def req_file(self):
        return os.path.join(self.out, "required-checks.txt")

    def write_req(self, content, mode=0o600):
        os.makedirs(self.out, mode=0o700, exist_ok=True)
        with open(self.req_file(), "w", encoding="utf-8") as f:
            f.write(content)
        os.chmod(self.req_file(), mode)

    def test_loader_reads_names_and_skips_comments_and_blanks(self):
        self.write_req("# the only required check\n\ntest (ubuntu-latest)  \n  lint\n# x\n")
        names, problem = ghw.load_required(self.req_file())
        self.assertEqual(names, frozenset(["test (ubuntu-latest)", "lint"]))
        self.assertIsNone(problem)

    def test_loader_absent_or_empty_means_alert_on_everything_without_a_problem(self):
        self.assertEqual(ghw.load_required(self.req_file()), (None, None))
        for content in ("", "\n\n", "# only comments\n"):
            self.write_req(content)
            self.assertEqual(ghw.load_required(self.req_file()), (None, None), repr(content))

    def test_loader_fails_closed_on_a_bad_file(self):
        self.write_req("lint\n", mode=0o644)
        names, problem = ghw.load_required(self.req_file())
        self.assertIsNone(names)
        self.assertIn("0600", problem)
        with open(self.req_file(), "wb") as f:
            f.write(b"\xff\xfe\x00bad")
        os.chmod(self.req_file(), 0o600)
        self.assertIsNone(ghw.load_required(self.req_file())[0])
        self.assertTrue(ghw.load_required(self.req_file())[1])
        self.write_req("x" * (ghw.REQUIRED_MAX_BYTES + 1))
        self.assertTrue(ghw.load_required(self.req_file())[1])
        os.unlink(self.req_file())
        os.mkdir(self.req_file())
        self.assertTrue(ghw.load_required(self.req_file())[1], "a directory is not a regular file")

    def test_loader_refuses_a_symlink(self):
        os.makedirs(self.out, mode=0o700, exist_ok=True)
        target = os.path.join(self.t, "elsewhere")
        with open(target, "w", encoding="utf-8") as f:
            f.write("lint\n")
        os.chmod(target, 0o600)
        os.symlink(target, self.req_file())
        names, problem = ghw.load_required(self.req_file())
        self.assertIsNone(names)
        self.assertTrue(problem)

    def test_receiver_reports_a_failed_optional_check_as_info(self):
        self.write_req("# required\ntest (ubuntu-latest)\n")
        _, port = self.start()
        self.post(port, "check_run", check_run(branch="main", name="lint"), delivery="r1")
        self.assertEqual(self.alerts(), [])
        self.assertEqual(len([ln for ln in self.log() if "INFO" in ln and "lint" in ln]), 1)
        self.post(port, "check_run", check_run(branch="main", name="test (ubuntu-latest)"), delivery="r2")
        self.assertEqual(len(self.alerts()), 1)

    def test_receiver_fails_closed_and_says_so_on_a_bad_list(self):
        self.write_req("test (ubuntu-latest)\n", mode=0o666)
        _, port = self.start()
        self.post(port, "check_run", check_run(branch="main", name="lint"), delivery="r1")
        alerts = self.alerts()
        self.assertEqual(len(alerts), 2, alerts)
        self.assertTrue(any("required-checks.txt" in ln for ln in alerts))

    def test_receiver_without_a_list_alerts_as_before_and_writes_no_line_about_it(self):
        _, port = self.start()
        self.post(port, "check_run", check_run(branch="main", name="lint"), delivery="r1")
        self.assertEqual(len(self.alerts()), 1)
        self.assertEqual([ln for ln in self.log() if "required-checks" in ln], [])


if __name__ == "__main__":
    unittest.main(verbosity=1)
