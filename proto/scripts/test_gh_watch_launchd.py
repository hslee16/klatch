"""Tests for install-launchd, gh-watch-forward and the stale webhook checks.

Split from test_gh_watch.py by area (#1730). Run every gh-watch test with:
python3 -I proto/scripts/test_gh_watch.py (this file alone also runs). Shared fixtures and the loaded
receiver and feed modules live in gh_watch_testlib.py."""
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import HERE, LAUNCHER, guard  # noqa: E402


class LaunchdTests(unittest.TestCase):
    """`gh-watch install-launchd` only PRINTS (#1343); `gh-watch-forward` is the reviewed wrapper the plist points to."""

    RECEIVER_LABEL = "dev.klatch.gh-watch-receiver"
    FORWARDER_LABEL = "dev.klatch.gh-watch-forwarder"
    SECRET_TEXT = "WRAPPERSECRETVALUE"

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = self.tmp.name
        self.bin = os.path.join(self.t, "bin")
        os.mkdir(self.bin)
        self.rec = os.path.join(self.t, "ran")
        for name in ("gh", "launchctl"):
            with open(os.path.join(self.bin, name), "w") as f:
                f.write('#!/bin/sh\necho "%s $@" >> "%s"\nexit 0\n' % (name, self.rec))
            os.chmod(os.path.join(self.bin, name), 0o755)
        self.state = os.path.join(self.t, "state")
        self.env = {"PATH": self.bin + ":/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}
        self.kbin = os.path.join(self.t, "klatch")  # an executable stand-in: install-launchd checks it (#1682)
        with open(self.kbin, "w") as f:
            f.write("#!/bin/sh\nexit 0\n")
        os.chmod(self.kbin, 0o755)
        self.khome = os.path.join(self.t, "factory-home")
        self.MEMBER = ["--as-member", "gh-watch", "--room", "factory-status"]
        self.FEED = ["--feed-room", "feed", "--feed-rate", "5", "--klatch-bin", self.kbin, "--klatch-home", self.khome,
                     *self.MEMBER]

    def tearDown(self):
        self.tmp.cleanup()

    def install(self, *args):
        r = subprocess.run([LAUNCHER, "install-launchd", "--out-dir", self.state, *args], env=self.env,
                           capture_output=True, text=True, timeout=30)
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout

    def plists(self, out):
        blocks = []
        rest = out
        while "<?xml" in rest:
            a = rest.index("<?xml")
            b = rest.index("</plist>", a) + len("</plist>")
            blocks.append(rest[a:b])
            rest = rest[b:]
        return blocks

    def test_prints_two_wellformed_plists(self):
        import plistlib
        out = self.install()
        blocks = self.plists(out)
        self.assertEqual(len(blocks), 2)
        parsed = [plistlib.loads(b.encode()) for b in blocks]
        self.assertEqual(sorted(p["Label"] for p in parsed), [self.FORWARDER_LABEL, self.RECEIVER_LABEL])
        for p in parsed:
            self.assertIs(p["KeepAlive"], True)
            self.assertIs(p["RunAtLoad"], True)
            self.assertGreaterEqual(p["ThrottleInterval"], 10)
            self.assertTrue(p["StandardOutPath"].startswith(self.state + "/"), p["StandardOutPath"])
            self.assertTrue(p["StandardErrorPath"].startswith(self.state + "/"), p["StandardErrorPath"])
            self.assertTrue(os.path.isabs(p["ProgramArguments"][0]))
            self.assertNotIn("EnvironmentVariables.SECRET", str(p))
        by = {p["Label"]: p for p in parsed}
        self.assertEqual(by[self.RECEIVER_LABEL]["ProgramArguments"][:2], [os.path.join(HERE, "gh-watch"), "serve"])
        self.assertEqual(by[self.FORWARDER_LABEL]["ProgramArguments"][0], os.path.join(HERE, "gh-watch-forward"))
        self.assertIn(os.path.join(self.state, "secret"), by[self.RECEIVER_LABEL]["ProgramArguments"])

    def parsed_plists(self, out):
        import plistlib
        return {p["Label"]: p for p in (plistlib.loads(b.encode()) for b in self.plists(out))}

    def test_the_feed_options_and_the_klatch_binary_go_to_the_receiver_only(self):
        # a feed started by hand (#1404) went off after a supervised restart because install-launchd refused the options
        # (#1729); the receiver refuses a feed without --klatch-bin, so that goes with it
        by = self.parsed_plists(self.install(*self.FEED))
        rec = by[self.RECEIVER_LABEL]["ProgramArguments"]
        for flag, value in (("--feed-room", "feed"), ("--feed-rate", "5"), ("--klatch-bin", self.kbin)):
            self.assertEqual(rec[rec.index(flag):rec.index(flag) + 2], [flag, value], rec)
        self.assertEqual(rec[:2], [os.path.join(HERE, "gh-watch"), "serve"])
        fwd = by[self.FORWARDER_LABEL]["ProgramArguments"]
        for flag in ("--feed-room", "--feed-rate", "--klatch-bin"):
            self.assertNotIn(flag, fwd)

    def test_without_feed_options_the_receiver_plist_has_none(self):
        rec = self.parsed_plists(self.install())[self.RECEIVER_LABEL]["ProgramArguments"]
        self.assertFalse([a for a in rec if a.startswith("--feed") or a == "--klatch-bin"], rec)

    def test_the_systemd_receiver_unit_gets_the_feed_options_and_the_forwarder_does_not(self):
        out = self.install("--systemd", *self.FEED)
        lines = [l for l in out.splitlines() if l.startswith("ExecStart=")]
        self.assertEqual(len(lines), 2, out)
        receiver = next(l for l in lines if "gh-watch serve" in l)
        forwarder = next(l for l in lines if "gh-watch-forward" in l)
        for text in ("--feed-room feed", "--feed-rate 5", "--klatch-bin " + self.kbin):
            self.assertIn(text, receiver)
        self.assertNotIn("--feed", forwarder)
        self.assertNotIn("--klatch-bin", forwarder)

    def test_the_feed_options_are_checked_as_the_receiver_checks_them_and_nothing_is_printed_when_they_fail(self):
        k = ["--klatch-bin", self.kbin, "--klatch-home", self.khome, *self.MEMBER]
        bad_sets = [
            ["--feed-room", "feed"],                                # no --klatch-bin: the receiver would refuse to start
            ["--feed-room", "gh-feed", *k],                         # only the room named feed starts muted
            ["--feed-room", "a b", *k], ["--feed-room", "", *k], ["--feed-room", "--klatch-bin"],
            ["--feed-room", "feed", "--feed-rate", "0", *k], ["--feed-room", "feed", "--feed-rate", "601", *k],
            ["--feed-room", "feed", "--feed-rate", "x", *k], ["--feed-room", "feed", "--feed-rate", "-1", *k],
            ["--feed-room", "feed", "--feed-rate", "--klatch-bin"],
            ["--feed-room", "feed", "--klatch-bin", "relative/klatch"],   # a plist needs an absolute program path
            ["--feed-room", "feed", "--klatch-bin", "/opt/has space/klatch"],
        ]
        for bad in bad_sets:
            r = subprocess.run([LAUNCHER, "install-launchd", "--out-dir", self.state, *bad], env=self.env,
                               capture_output=True, text=True, timeout=30)
            self.assertNotEqual(r.returncode, 0, bad)
            self.assertEqual(r.stdout, "", bad)
            self.assertRegex(r.stderr, "feed|klatch-bin", bad)
        for good_rate in ("1", "600"):
            self.install("--feed-room", "feed", "--feed-rate", good_rate, *k)

    def test_klatch_home_member_and_room_go_to_the_receiver_only_and_complete_the_claim_setup(self):
        # #1682: without them the durable receiver never held the watch:gh claim
        by = self.parsed_plists(self.install("--klatch-bin", self.kbin, "--klatch-home", self.khome, *self.MEMBER))
        rec = by[self.RECEIVER_LABEL]
        args = rec["ProgramArguments"]
        for flag, value in (("--klatch-bin", self.kbin), ("--as-member", "gh-watch"), ("--room", "factory-status")):
            self.assertEqual(args[args.index(flag):args.index(flag) + 2], [flag, value], args)
        self.assertEqual(rec["EnvironmentVariables"]["KLATCH_HOME"], self.khome)
        self.assertIn("PATH", rec["EnvironmentVariables"])
        fwd = by[self.FORWARDER_LABEL]
        self.assertFalse([a for a in fwd["ProgramArguments"] if a in ("--klatch-bin", "--as-member", "--room")])
        self.assertNotIn("KLATCH_HOME", fwd["EnvironmentVariables"])

    def test_without_the_claim_options_the_plist_has_no_klatch_home(self):
        rec = self.parsed_plists(self.install())[self.RECEIVER_LABEL]
        self.assertEqual(list(rec["EnvironmentVariables"]), ["PATH"])

    def test_the_systemd_unit_gets_klatch_home_for_the_receiver_only(self):
        out = self.install("--systemd", "--klatch-bin", self.kbin, "--klatch-home", self.khome, *self.MEMBER)
        self.assertEqual(out.count("Environment=KLATCH_HOME=" + self.khome), 1, out)
        receiver = out[out.index("gh-watch-receiver.service\n"):out.index("gh-watch-forwarder.service\n")]
        self.assertIn("Environment=KLATCH_HOME=" + self.khome, receiver)
        for text in ("--as-member gh-watch", "--room factory-status"):
            self.assertIn(text, receiver)
        self.assertNotIn("KLATCH_HOME", self.install("--systemd"))

    def test_the_claim_options_are_checked_and_nothing_is_printed_when_they_fail(self):
        live = os.path.join(self.t, ".klatch")
        os.makedirs(os.path.join(live, "sub"))
        link = os.path.join(self.t, "link")
        os.symlink(live, link)
        notexec = os.path.join(self.t, "notexec")
        open(notexec, "w").close()
        os.chmod(notexec, 0o644)
        k = ["--klatch-bin", self.kbin]
        h = ["--klatch-home", self.khome]
        bad_sets = [
            k + h,                                                       # no member and room: the receiver refuses
            k + self.MEMBER,                                             # no KLATCH_HOME: it would use the live store
            h + self.MEMBER,                                             # a home without a binary does nothing
            ["--as-member", "x"], ["--room", "y"],
            ["--klatch-bin", "relative/klatch", *h, *self.MEMBER],
            ["--klatch-bin", notexec, *h, *self.MEMBER],
            ["--klatch-bin", os.path.join(self.t, "missing"), *h, *self.MEMBER],
            [*k, "--klatch-home", "relative/home", *self.MEMBER],
            [*k, "--klatch-home", os.path.join(self.t, "has space"), *self.MEMBER],
            [*k, "--klatch-home", live, *self.MEMBER],
            [*k, "--klatch-home", os.path.join(live, "sub"), *self.MEMBER],
            [*k, "--klatch-home", link, *self.MEMBER],
            [*k, "--klatch-home", os.path.join(self.t, ".KLATCH", "x"), *self.MEMBER],
            [*k, *h, "--as-member", "a b", "--room", "r"],
            [*k, *h, "--as-member", "m", "--room", ""],
            [*k, *h, "--as-member", "m"],
        ]
        for bad in bad_sets:
            r = subprocess.run([LAUNCHER, "install-launchd", "--out-dir", self.state, *bad], env=self.env,
                               capture_output=True, text=True, timeout=30)
            self.assertNotEqual(r.returncode, 0, bad)
            self.assertEqual(r.stdout, "", bad)
            self.assertRegex(r.stderr, "klatch-bin|klatch-home|as-member|room", bad)
        self.install(*k, *h, *self.MEMBER)
        self.assertFalse(os.path.exists(self.rec), "nothing was run")
        self.assertFalse(os.path.exists(self.khome), "nothing was created")

    def test_the_default_output_is_unchanged_without_the_claim_options(self):
        out = self.install()
        for text in ("--as-member", "--room", "KLATCH_HOME", "--klatch-bin", "--klatch-home"):
            self.assertNotIn(text, out)

    def test_plutil_lint_when_available(self):
        import shutil
        if not shutil.which("plutil"):
            self.skipTest("no plutil")
        for i, b in enumerate(self.plists(self.install())):
            path = os.path.join(self.t, "x%d.plist" % i)
            with open(path, "w") as f:
                f.write(b)
            r = subprocess.run(["plutil", "-lint", path], capture_output=True, text=True)
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_no_secret_and_loopback_only(self):
        os.makedirs(self.state, mode=0o700)
        with open(os.path.join(self.state, "secret"), "w") as f:
            f.write(self.SECRET_TEXT + "\n")
        os.chmod(os.path.join(self.state, "secret"), 0o600)
        out = self.install("--port", "9911")
        self.assertNotIn(self.SECRET_TEXT, out)
        for b in self.plists(out):
            self.assertNotIn("--secret ", b)
            self.assertNotIn("0.0.0.0", b)
        self.assertIn("127.0.0.1", out)
        self.assertNotIn("0.0.0.0", out)
        self.assertIn("9911", out)

    def test_tells_the_human_to_stop_a_nohup_receiver_first(self):
        out = self.install()
        self.assertIn("gh-watch ensure", out)
        self.assertIn("stop it first", out)

    def test_prints_launchctl_commands_and_ps_note(self):
        out = self.install()
        for label in (self.RECEIVER_LABEL, self.FORWARDER_LABEL):
            self.assertIn("launchctl bootstrap gui/$(id -u) ", out)
            self.assertIn("launchctl bootout gui/$(id -u)/" + label, out)
            self.assertIn("launchctl print gui/$(id -u)/" + label, out)
        self.assertIn("visible in ps", out)
        self.assertIn("#1333", out)
        self.assertIn("~/Library/LaunchAgents", out)

    def test_runs_nothing_and_writes_nothing(self):
        self.install()
        self.install("--systemd")
        self.assertFalse(os.path.exists(self.rec), "install-launchd ran gh or launchctl")
        self.assertFalse(os.path.exists(os.path.join(self.t, "Library")))
        self.assertFalse(os.path.exists(self.state), "install-launchd created the state dir")

    def test_systemd_variant(self):
        out = self.install("--systemd")
        self.assertEqual(self.plists(out), [])
        self.assertEqual(out.count("[Unit]"), 2)
        self.assertEqual(out.count("[Service]"), 2)
        self.assertEqual(out.count("Restart=always"), 2)
        self.assertIn("RestartSec=", out)
        self.assertIn("WantedBy=default.target", out)
        self.assertIn("ExecStart=" + os.path.join(HERE, "gh-watch") + " serve", out)
        self.assertIn("ExecStart=" + os.path.join(HERE, "gh-watch-forward"), out)
        self.assertIn("systemctl --user enable --now", out)
        self.assertIn("StandardOutput=append:" + self.state + "/", out)
        self.assertNotIn(self.SECRET_TEXT, out)

    def test_status_reports_launchd_jobs_with_fake_launchctl(self):
        env = dict(self.env)
        with open(os.path.join(self.bin, "launchctl"), "w") as f:
            f.write('#!/bin/sh\necho "launchctl $@" >> "%s"\n'
                    'case "$2" in */%s) exit 0 ;; *) exit 113 ;; esac\n' % (self.rec, self.RECEIVER_LABEL))
        with open(os.path.join(self.bin, "ps"), "w") as f:
            f.write("#!/bin/sh\necho /sbin/launchd\n")
        os.chmod(os.path.join(self.bin, "ps"), 0o755)
        r = subprocess.run([LAUNCHER, "status", "--out-dir", self.state, "--port", "1"], env=env,
                           capture_output=True, text=True, timeout=30)
        self.assertIn("launchd receiver job (" + self.RECEIVER_LABEL + "): loaded", r.stdout)
        self.assertIn("launchd forwarder job (" + self.FORWARDER_LABEL + "): not loaded", r.stdout)
        with open(self.rec) as f:
            calls = f.read().splitlines()
        self.assertEqual(len(calls), 2)
        for c in calls:
            self.assertTrue(c.startswith("launchctl print gui/"), c)
        self.assertFalse(any(c.startswith("gh") for c in calls))

    def test_status_skips_launchd_lines_without_launchctl(self):
        os.remove(os.path.join(self.bin, "launchctl"))
        env = {"PATH": self.bin, "HOME": self.t, "TMPDIR": self.t}
        # a PATH with only the fake bin (ps and friends are symlinked in) so launchctl is truly absent
        for tool in ("ps", "head", "python3", "id", "kill", "dirname", "cat", "env", "bash"):
            import shutil
            src = shutil.which(tool, path="/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin")
            if src and not os.path.exists(os.path.join(self.bin, tool)):
                os.symlink(src, os.path.join(self.bin, tool))
        r = subprocess.run([LAUNCHER, "status", "--out-dir", self.state, "--port", "1"], env=env,
                           capture_output=True, text=True, timeout=30)
        self.assertNotIn("launchd", r.stdout)
        self.assertNotIn("launchctl", r.stderr)

    # --- the forwarder wrapper ---
    FORWARD = os.path.join(HERE, "gh-watch-forward")

    def run_forward(self, *args):
        return subprocess.run([self.FORWARD, "--out-dir", self.state, *args], env=self.env, capture_output=True,
                              text=True, timeout=30)

    def test_wrapper_refuses_missing_secret(self):
        r = self.run_forward()
        self.assertNotEqual(r.returncode, 0)
        self.assertFalse(os.path.exists(self.rec), "gh ran with no secret file")

    def test_wrapper_refuses_loose_mode(self):
        os.makedirs(self.state, mode=0o700)
        path = os.path.join(self.state, "secret")
        with open(path, "w") as f:
            f.write(self.SECRET_TEXT + "\n")
        os.chmod(path, 0o644)
        r = self.run_forward()
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("0600", r.stderr)
        self.assertNotIn(self.SECRET_TEXT, r.stdout + r.stderr)
        self.assertFalse(os.path.exists(self.rec), "gh ran with a loose secret file")

    def test_wrapper_execs_gh_webhook_forward_and_never_echoes(self):
        os.makedirs(self.state, mode=0o700)
        path = os.path.join(self.state, "secret")
        with open(path, "w") as f:
            f.write(self.SECRET_TEXT + "\n")
        os.chmod(path, 0o600)
        r = self.run_forward("--port", "9911")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn(self.SECRET_TEXT, r.stdout + r.stderr)
        with open(self.rec) as f:
            calls = f.read().splitlines()
        self.assertEqual(len(calls), 1, calls)
        self.assertTrue(calls[0].startswith("gh webhook forward "), calls[0])
        self.assertIn("--repo=hslee16/klatch", calls[0])
        self.assertIn("--url=http://127.0.0.1:9911/hook", calls[0])
        self.assertIn("--secret " + self.SECRET_TEXT, calls[0])

    def test_wrapper_source_has_no_other_gh_call(self):
        with open(self.FORWARD, encoding="utf-8") as f:
            src = f.read()
        self.assertNotIn("auth status", src)
        # since #1350 the wrapper runs gh as a supervised child (it reads its stderr); still exactly one gh call
        self.assertNotIn("exec gh ", src)
        gh_lines = [l for l in src.splitlines() if l.strip().startswith("gh ")]
        self.assertEqual(len(gh_lines), 1, gh_lines)
        self.assertTrue(gh_lines[0].strip().startswith("gh webhook forward "), gh_lines)


class StaleHookTests(unittest.TestCase):
    """#1350: a killed forwarder leaves its development webhook; `gh webhook forward` then fails 422 on every restart.
    The wrapper exits 75 with one clear line; `gh-watch clean-hooks` reads the hook list and PRINTS the delete command."""

    FORWARD = os.path.join(HERE, "gh-watch-forward")
    SECRET_TEXT = "STALESECRETVALUE"
    HOOK_URL = "https://webhook-forwarder.github.com/hook"
    LINE = "stale webhook on the repository: run gh-watch clean-hooks"

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.t = self.tmp.name
        self.bin = os.path.join(self.t, "bin")
        os.mkdir(self.bin)
        self.rec = os.path.join(self.t, "ran")
        self.fwd_err = os.path.join(self.t, "fwd.err")
        self.fwd_rc = os.path.join(self.t, "fwd.rc")
        self.hooks = os.path.join(self.t, "hooks.json")
        self.state = os.path.join(self.t, "state")
        os.makedirs(self.state, mode=0o700)
        with open(os.path.join(self.bin, "gh"), "w") as f:
            f.write('''#!/bin/sh
echo "gh $@" >> "%s"
case "$1" in
  webhook) cat "%s" >&2; exit "$(cat "%s")" ;;
  api) case "$*" in *DELETE*) echo deleted; exit 0 ;; *) cat "%s"; exit 0 ;; esac ;;
esac
exit 0
''' % (self.rec, self.fwd_err, self.fwd_rc, self.hooks))
        os.chmod(os.path.join(self.bin, "gh"), 0o755)
        self.set_forward(1, "Error: error creating webhook: HTTP 422: Validation Failed: Hook already exists on this repository\n")
        self.set_hooks([])
        self.env = {"PATH": self.bin + ":/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}
        path = os.path.join(self.state, "secret")
        with open(path, "w") as f:
            f.write(self.SECRET_TEXT + "\n")
        os.chmod(path, 0o600)

    def tearDown(self):
        self.tmp.cleanup()

    def set_forward(self, rc, err):
        with open(self.fwd_rc, "w") as f:
            f.write("%d\n" % rc)
        with open(self.fwd_err, "w") as f:
            f.write(err)

    def set_hooks(self, hooks):
        with open(self.hooks, "w") as f:
            json.dump(hooks, f)

    def calls(self):
        try:
            with open(self.rec) as f:
                return f.read().splitlines()
        except OSError:
            return []

    def forward(self):
        return subprocess.run([self.FORWARD, "--out-dir", self.state], env=self.env, capture_output=True, text=True,
                              timeout=30)

    def launcher(self, *args):
        return subprocess.run([LAUNCHER, *args, "--out-dir", self.state], env=self.env, capture_output=True,
                              text=True, timeout=30)

    def hook(self, hid, name="cli", url=None):
        return {"id": hid, "name": name, "active": True, "config": {"url": url or self.HOOK_URL, "content_type": "json"}}

    # --- the wrapper ---
    def test_wrapper_422_hook_exists_exits_75_with_one_line(self):
        r = self.forward()
        self.assertEqual(r.returncode, 75, r.stdout + r.stderr)
        self.assertEqual(r.stderr.count(self.LINE), 1, r.stderr)
        self.assertNotIn(self.SECRET_TEXT, r.stdout + r.stderr)
        self.assertTrue(os.path.exists(os.path.join(self.state, "forwarder.stale")))
        self.assertEqual(len(self.calls()), 1, self.calls())
        self.assertTrue(self.calls()[0].startswith("gh webhook forward "))

    def test_wrapper_other_failure_keeps_its_status_and_clears_the_marker(self):
        with open(os.path.join(self.state, "forwarder.stale"), "w") as f:
            f.write("old\n")
        self.set_forward(1, "Error: something else broke\n")
        r = self.forward()
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn("something else broke", r.stderr)
        self.assertNotIn(self.LINE, r.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.state, "forwarder.stale")))

    def test_wrapper_other_status_with_hook_text_is_not_stale(self):
        self.set_forward(2, "Hook already exists\n")
        r = self.forward()
        self.assertEqual(r.returncode, 2)
        self.assertNotIn(self.LINE, r.stderr)

    def test_wrapper_success_clears_marker_and_never_echoes_secret(self):
        with open(os.path.join(self.state, "forwarder.stale"), "w") as f:
            f.write("old\n")
        self.set_forward(0, "")
        r = self.forward()
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.state, "forwarder.stale")))

    def test_wrapper_stderr_secret_is_redacted(self):
        self.set_forward(1, "Error: bad flag --secret %s\n" % self.SECRET_TEXT)
        r = self.forward()
        self.assertEqual(r.returncode, 1)
        self.assertNotIn(self.SECRET_TEXT, r.stdout + r.stderr)

    def test_wrapper_sigterm_reaches_gh_and_exits(self):
        with open(os.path.join(self.bin, "gh"), "w") as f:
            f.write('#!/bin/sh\ntrap \'echo term > "%s"; exit 0\' TERM\necho up > "%s"\nn=0; while [ $n -lt 120 ]; do sleep 1; n=$((n+1)); done\n'
                    % (os.path.join(self.t, "got-term"), os.path.join(self.t, "up")))
        p = subprocess.Popen([self.FORWARD, "--out-dir", self.state], env=self.env, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL)
        guard(p.pid)
        try:
            deadline = time.time() + 20
            while not os.path.exists(os.path.join(self.t, "up")) and time.time() < deadline:
                time.sleep(0.05)
            self.assertTrue(os.path.exists(os.path.join(self.t, "up")), "fake gh did not start")
            p.send_signal(signal.SIGTERM)
            p.wait(timeout=20)
            self.assertTrue(os.path.exists(os.path.join(self.t, "got-term")), "SIGTERM did not reach gh")
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()

    # --- clean-hooks ---
    def test_clean_hooks_lists_stale_cli_hook_and_prints_the_delete_command(self):
        self.set_hooks([self.hook(111, name="web", url="https://example.com/x"), self.hook(222)])
        r = self.launcher("clean-hooks")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("gh api -X DELETE repos/hslee16/klatch/hooks/222", r.stdout)
        self.assertNotIn("hooks/111", r.stdout)
        self.assertEqual(self.calls(), ["gh api repos/hslee16/klatch/hooks"])

    def test_clean_hooks_ignores_a_cli_hook_with_another_url_and_a_web_hook_with_the_forwarding_url(self):
        self.set_hooks([self.hook(5, name="cli", url="https://example.com/hook"), self.hook(6, name="web")])
        r = self.launcher("clean-hooks")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertNotIn("DELETE", r.stdout)
        self.assertIn("no stale", r.stdout)

    def test_clean_hooks_none_says_so(self):
        r = self.launcher("clean-hooks")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("no stale", r.stdout)
        self.assertNotIn("DELETE", r.stdout)

    def test_clean_hooks_runs_no_delete_and_has_no_delete_flag(self):
        self.set_hooks([self.hook(222)])
        r = self.launcher("clean-hooks")
        self.assertEqual(r.returncode, 0)
        self.assertFalse(any("DELETE" in c for c in self.calls()), self.calls())
        r = self.launcher("clean-hooks", "--delete-stale")
        self.assertNotEqual(r.returncode, 0)
        self.assertFalse(any("DELETE" in c for c in self.calls()), self.calls())

    def test_clean_hooks_gh_failure_is_reported(self):
        with open(os.path.join(self.bin, "gh"), "w") as f:
            f.write('#!/bin/sh\necho "HTTP 403" >&2\nexit 1\n')
        r = self.launcher("clean-hooks")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("admin:repo_hook", r.stdout + r.stderr)

    # --- clean-hooks clears the stale marker once it verified no stale hook is left (#2707) ---
    def marker(self):
        return os.path.join(self.state, "forwarder.stale")

    def write_marker(self):
        with open(self.marker(), "w") as f:
            f.write(self.LINE + "\n")

    def status_with_receiver_up(self):
        """`gh-watch status` with a fake ps (no forwarder), a listening socket and this process as the receiver pid."""
        with open(os.path.join(self.bin, "ps"), "w") as f:
            f.write("#!/bin/sh\necho /sbin/launchd\n")
        os.chmod(os.path.join(self.bin, "ps"), 0o755)
        with open(os.path.join(self.bin, "launchctl"), "w") as f:
            f.write("#!/bin/sh\nexit 1\n")
        os.chmod(os.path.join(self.bin, "launchctl"), 0o755)
        srv = socket.socket()
        srv.bind(("127.0.0.1", 0))
        srv.listen(5)
        self.addCleanup(srv.close)
        with open(os.path.join(self.state, "gh-watch.pid"), "w") as f:
            f.write("%d\n" % os.getpid())
        return subprocess.run([LAUNCHER, "status", "--out-dir", self.state, "--port", str(srv.getsockname()[1])],
                              env=self.env, capture_output=True, text=True, timeout=30)

    def test_clean_hooks_removes_the_marker_when_no_stale_hook_is_left(self):
        self.write_marker()
        self.set_hooks([self.hook(5, name="cli", url="https://example.com/hook"), self.hook(6, name="web")])
        r = self.launcher("clean-hooks")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertFalse(os.path.exists(self.marker()), "the marker lingers")
        self.assertIn("forwarder.stale", r.stdout)
        self.assertFalse(any("DELETE" in c for c in self.calls()), self.calls())
        s = self.status_with_receiver_up()
        self.assertEqual(s.returncode, 4, s.stdout + s.stderr)
        self.assertNotIn("stale webhook", s.stdout)

    def test_clean_hooks_keeps_the_marker_while_a_stale_hook_remains(self):
        self.write_marker()
        self.set_hooks([self.hook(222)])
        r = self.launcher("clean-hooks")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertTrue(os.path.exists(self.marker()))
        self.assertIn("gh api -X DELETE repos/hslee16/klatch/hooks/222", r.stdout)
        self.assertIn("marker", r.stdout)
        s = self.status_with_receiver_up()
        self.assertEqual(s.returncode, 5, s.stdout + s.stderr)

    def test_clean_hooks_keeps_the_marker_when_gh_fails(self):
        self.write_marker()
        with open(os.path.join(self.bin, "gh"), "w") as f:
            f.write('#!/bin/sh\necho "HTTP 403" >&2\nexit 1\n')
        r = self.launcher("clean-hooks")
        self.assertNotEqual(r.returncode, 0)
        self.assertTrue(os.path.exists(self.marker()))

    def test_clean_hooks_keeps_the_marker_when_the_answer_is_not_json(self):
        self.write_marker()
        with open(self.hooks, "w") as f:
            f.write("not json")
        r = self.launcher("clean-hooks")
        self.assertNotEqual(r.returncode, 0)
        self.assertTrue(os.path.exists(self.marker()))

    def test_clean_hooks_without_a_marker_still_says_no_stale(self):
        r = self.launcher("clean-hooks")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("no stale", r.stdout)

    def test_other_subcommands_still_run_no_gh(self):
        for cmd in ("status", "install-launchd", "forward-command"):
            subprocess.run([LAUNCHER, cmd, "--out-dir", self.state, "--port", "1"] if cmd == "status" else [LAUNCHER, cmd, "--out-dir", self.state],
                           env=self.env, capture_output=True, text=True, timeout=30)
        self.assertEqual(self.calls(), [])


if __name__ == "__main__":
    unittest.main(verbosity=1)
