"""Tests for posting through a verified member (#1337): `--identity-file` on the receiver and on install-launchd.

The bundle is a TEST stand-in written inside each test (a made-up token in a mode 0600 file in a temporary directory);
the klatch binary is a fake that records its argv and environment. No real credential is issued, no store is opened and
~/.klatch is never touched. Shared fixtures are in test_gh_watch_receiver.py (ReceiverTests helpers) and
gh_watch_testlib.py."""
import os
import plistlib
import subprocess
import sys
import time
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import LAUNCHER, ghw, pr  # noqa: E402
import test_gh_watch_receiver as receiver_tests  # noqa: E402  (a module import, so ReceiverTests runs once)

TOKEN = "TESTBUNDLEKEYMATERIAL0123456789"
CLAIM = ghw.CLAIM


class IdentityBase(unittest.TestCase):
    """A temporary directory with a mode 0600 test bundle outside any repository, and the receiver test helpers."""

    def setUp(self):
        self.h = receiver_tests.ReceiverTests(methodName="start")  # its helpers (start, post, env), not its tests
        self.h.setUp()
        self.t = self.h.t
        self.ident = os.path.join(self.t, "keys", "bundle.json")
        self.write_bundle(self.ident)
        self.calls = os.path.join(self.t, "calls")

    def tearDown(self):
        self.h.tearDown()

    def write_bundle(self, path, mode=0o600):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write('{"token": "%s"}\n' % TOKEN)
        os.chmod(path, mode)

    def fake(self):
        """A klatch that appends one line per call: argv, then IDENT=<KLATCH_IDENTITY_FILE or unset>, NAME=..., GHW=..."""
        fake = os.path.join(self.t, "klatch")
        with open(fake, "w") as f:
            f.write('#!/bin/sh\nprintf "%%s IDENT=%%s NAME=%%s GHW=%%s\\n" "$*" "${KLATCH_IDENTITY_FILE-unset}" '
                    '"${KLATCH_NAME-unset}" "${GH_WATCH_IDENTITY_FILE-unset}" >> "%s"\nexit 0\n' % self.calls)
        os.chmod(fake, 0o755)
        return fake

    def recorded(self):
        """The calls, without the credential end question (#2864, test_gh_watch_expiry.py), which runs on a thread."""
        if not os.path.exists(self.calls):
            return []
        with open(self.calls) as f:
            return [line for line in f.read().splitlines() if not line.startswith("credential-end ")]

    def wait_for(self, pred, what):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if pred():
                return
            time.sleep(0.05)  # bounded poll, in the test process only
        self.fail("timed out waiting for " + what)

    def args(self, *extra):
        return ["--klatch-bin", self.fake(), "--room", "status", "--no-claim", *extra]

    def refused(self, *args, env=None):
        """The stderr of a receiver that refused to start (exit 2)."""
        p, _ = self.h.start(*args, expect_ready=False, env=env)
        _, err = p.communicate(timeout=15)
        self.assertEqual(p.returncode, 2, err)
        return err

    def log_text(self):
        with open(os.path.join(self.h.out, "gh-watch.log")) as f:
            return f.read()


class IdentityPostTests(IdentityBase):
    def test_the_post_gets_the_identity_file_and_no_typed_name(self):
        _, port = self.h.start(*self.args("--identity-file", self.ident), env={"KLATCH_NAME": "typed-name"})
        self.h.post(port, "pull_request", pr(), delivery="i1")
        self.wait_for(lambda: self.recorded(), "the post")
        lines = self.recorded()
        self.assertEqual(lines, ["post status INFO PR #7 opened IDENT=%s NAME=unset GHW=unset" % self.ident])

    def test_the_path_and_the_key_material_are_never_in_argv_or_the_log(self):
        _, port = self.h.start(*self.args("--identity-file", self.ident))
        self.h.post(port, "pull_request", pr(), delivery="i1")
        self.wait_for(lambda: self.recorded(), "the post")
        argv_text = [line.split(" IDENT=")[0] for line in self.recorded()]
        for text in argv_text + [self.log_text()]:
            self.assertNotIn(self.ident, text)
            self.assertNotIn("bundle.json", text)
            self.assertNotIn(TOKEN, text)

    def test_the_path_can_come_in_the_environment_and_is_not_passed_on_under_that_name(self):
        _, port = self.h.start(*self.args(), env={CLAIM.IDENTITY_ENV: self.ident})
        self.h.post(port, "pull_request", pr(), delivery="i1")
        self.wait_for(lambda: self.recorded(), "the post")
        self.assertEqual(self.recorded(), ["post status INFO PR #7 opened IDENT=%s NAME=unset GHW=unset" % self.ident])

    def test_the_receiver_removes_the_path_from_its_own_environment(self):
        with mock.patch.dict(os.environ, {CLAIM.IDENTITY_ENV: self.ident, "KLATCH_IDENTITY_FILE": self.ident}):
            rc = ghw.main(["--secret-file", os.path.join(self.t, "missing"), "--out-dir", self.h.out])
            self.assertEqual(rc, 2)  # stopped at the secret file, after the environment was cleaned
            self.assertNotIn(CLAIM.IDENTITY_ENV, os.environ)
            self.assertNotIn("KLATCH_IDENTITY_FILE", os.environ)

    def test_the_post_environment_is_built_from_scratch_for_the_bundle_variables(self):
        stray = {CLAIM.IDENTITY_ENV: "/stray/one", "KLATCH_IDENTITY_FILE": "/stray/two", "KLATCH_NAME": "typed"}
        for identity, want in ((self.ident, "IDENT=%s NAME=unset GHW=unset" % self.ident),
                               (None, "IDENT=unset NAME=m GHW=unset")):
            if os.path.exists(self.calls):
                os.unlink(self.calls)
            with mock.patch.dict(os.environ, stray):
                sink = ghw.Sink(os.path.join(self.t, "sink"), self.fake(), "m" if identity is None else None, "status",
                                "INFO", identity_file=identity)
                self.assertEqual(sink.klatch(["post", "status", "x"])[0], 0)
            self.assertEqual(self.recorded(), ["post status x " + want])
            os.close(sink.fd)

    def test_a_typed_name_still_works_without_an_identity_file_and_a_stray_bundle_variable_is_dropped(self):
        _, port = self.h.start("--klatch-bin", self.fake(), "--as-member", "gh-watch", "--room", "status",
                               "--no-claim", env={"KLATCH_IDENTITY_FILE": self.ident})
        self.h.post(port, "pull_request", pr(), delivery="i1")
        self.wait_for(lambda: self.recorded(), "the post")
        self.assertEqual(self.recorded(), ["post status INFO PR #7 opened IDENT=unset NAME=gh-watch GHW=unset"])

    def test_the_claim_is_taken_as_the_verified_member_too(self):
        self.h.start("--klatch-bin", self.fake(), "--room", "status", "--identity-file", self.ident, "--claim-ttl", "6",
                     "--claim-renew", "1")
        self.wait_for(lambda: any(line.startswith("claim status watch:gh") for line in self.recorded()), "the claim")
        claim = [line for line in self.recorded() if line.startswith("claim ")][0]
        self.assertTrue(claim.endswith("IDENT=%s NAME=unset GHW=unset" % self.ident), claim)

    def test_the_start_line_names_the_check_without_the_path(self):
        self.h.start(*self.args("--identity-file", self.ident))
        text = self.log_text()
        self.assertIn("identity file", text)
        self.assertIn("credentialed", text)
        self.assertNotIn(self.ident, text)

    def test_a_file_that_changes_after_the_start_stops_the_posts_with_one_alert(self):
        _, port = self.h.start(*self.args("--identity-file", self.ident))
        os.chmod(self.ident, 0o644)
        self.h.post(port, "pull_request", pr(), delivery="i1")
        self.h.post(port, "pull_request", pr(number=8), delivery="i2")
        self.assertEqual(self.recorded(), [])
        alerts = [line for line in self.log_text().splitlines() if "identity file refused" in line]
        self.assertEqual(len(alerts), 1, alerts)
        self.assertIn("ALERT", alerts[0])
        self.assertNotIn(self.ident, alerts[0])


class IdentityRefusalTests(IdentityBase):
    def check_refused(self, why, *extra, env=None):
        err = self.refused(*self.args(*extra), env=env)
        self.assertIn(why, err)
        self.assertNotIn(self.ident, err)
        self.assertNotIn(TOKEN, err)
        self.assertEqual(self.recorded(), [])

    def test_mode_0644_0640_0400_and_0700_are_refused(self):
        for mode in (0o644, 0o640, 0o400, 0o700):
            os.chmod(self.ident, mode)
            self.check_refused("mode 0600", "--identity-file", self.ident)

    def test_a_symlink_is_refused(self):
        link = os.path.join(self.t, "keys", "link.json")
        os.symlink(self.ident, link)
        err = self.refused(*self.args("--identity-file", link))
        self.assertIn("symlink", err)

    def test_a_file_inside_a_git_repository_is_refused(self):
        repo = os.path.join(self.t, "repo")
        os.makedirs(os.path.join(repo, ".git"))
        inside = os.path.join(repo, "sub", "bundle.json")
        self.write_bundle(inside)
        err = self.refused(*self.args("--identity-file", inside))
        self.assertIn("git repository", err)

    def test_a_file_under_dot_claude_is_refused(self):
        inside = os.path.join(self.t, ".claude", "keys", "bundle.json")  # HOME is self.t in the receiver's environment
        self.write_bundle(inside)
        err = self.refused(*self.args("--identity-file", inside))
        self.assertIn("~/.claude", err)

    def test_a_missing_file_a_directory_and_a_relative_path_are_refused(self):
        self.assertIn("cannot read", self.refused(*self.args("--identity-file", os.path.join(self.t, "nope"))))
        self.assertIn("not a regular file", self.refused(*self.args("--identity-file", self.t)))
        self.assertIn("absolute path", self.refused(*self.args("--identity-file", "keys/bundle.json")))

    def test_both_options_are_refused(self):
        err = self.refused("--klatch-bin", self.fake(), "--room", "status", "--as-member", "gh-watch",
                           "--identity-file", self.ident)
        self.assertIn("mutually exclusive", err)
        err = self.refused("--klatch-bin", self.fake(), "--room", "status", "--as-member", "gh-watch",
                           env={CLAIM.IDENTITY_ENV: self.ident})
        self.assertIn("mutually exclusive", err)

    def test_an_identity_file_needs_a_klatch_binary_and_a_room(self):
        self.assertIn("need --klatch-bin", self.refused("--identity-file", self.ident))
        self.assertIn("--room", self.refused("--klatch-bin", self.fake(), "--identity-file", self.ident))

    def test_a_file_owned_by_someone_else_is_refused(self):
        with mock.patch.object(os, "getuid", return_value=os.getuid() + 1):
            self.assertIn("not owned", CLAIM.check_identity_file(self.ident))
        self.assertIsNone(CLAIM.check_identity_file(self.ident))

    def test_the_check_never_reads_or_returns_the_content_or_the_path(self):
        os.chmod(self.ident, 0o644)
        text = CLAIM.check_identity_file(self.ident)
        self.assertNotIn(TOKEN, text)
        self.assertNotIn(self.ident, text)


class IdentityLaunchdTests(unittest.TestCase):
    def setUp(self):
        self.h = receiver_tests.ReceiverTests(methodName="start")
        self.h.setUp()
        self.t = self.h.t
        self.ident = os.path.join(self.t, "keys", "bundle.json")
        os.makedirs(os.path.dirname(self.ident))
        with open(self.ident, "w") as f:
            f.write(TOKEN)
        os.chmod(self.ident, 0o600)
        self.kbin = os.path.join(self.t, "klatch")
        with open(self.kbin, "w") as f:
            f.write("#!/bin/sh\nexit 0\n")
        os.chmod(self.kbin, 0o755)
        self.base = ["--out-dir", os.path.join(self.t, "state"), "--klatch-bin", self.kbin, "--klatch-home",
                     os.path.join(self.t, "factory-home"), "--room", "factory-status"]
        self.env = {"PATH": "/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}

    def tearDown(self):
        self.h.tearDown()

    def install(self, *args):
        return subprocess.run([LAUNCHER, "install-launchd", *self.base, *args], env=self.env, capture_output=True,
                              text=True, timeout=30)

    def receiver_plist(self, out):
        start = out.index("<?xml")
        return plistlib.loads(out[start:out.index("</plist>", start) + len("</plist>")].encode())

    def test_the_plist_carries_the_path_and_no_key_material(self):
        r = self.install("--identity-file", self.ident, "--feed-room", "feed")
        self.assertEqual(r.returncode, 0, r.stderr)
        d = self.receiver_plist(r.stdout)
        env = d["EnvironmentVariables"]
        self.assertEqual(env["GH_WATCH_IDENTITY_FILE"], self.ident)
        self.assertNotIn("KLATCH_IDENTITY_FILE", env)
        self.assertNotIn("KLATCH_NAME", env)
        self.assertEqual(env["KLATCH_HOME"], os.path.join(self.t, "factory-home"))
        self.assertNotIn("--as-member", d["ProgramArguments"])
        self.assertNotIn(self.ident, d["ProgramArguments"])
        self.assertIn("--room", d["ProgramArguments"])
        self.assertNotIn(TOKEN, r.stdout)
        self.assertNotIn(TOKEN, r.stderr)

    def test_the_forwarder_plist_does_not_carry_the_path(self):
        r = self.install("--identity-file", self.ident)
        forwarder = r.stdout[r.stdout.index("</plist>"):]
        self.assertNotIn(self.ident, forwarder)

    def test_the_systemd_unit_carries_only_the_path(self):
        r = self.install("--identity-file", self.ident, "--systemd")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("Environment=GH_WATCH_IDENTITY_FILE=%s\n" % self.ident, r.stdout)
        exec_line = [ln for ln in r.stdout.splitlines() if ln.startswith("ExecStart=")][0]
        self.assertNotIn(self.ident, exec_line)
        self.assertNotIn("--as-member", exec_line)
        self.assertNotIn(TOKEN, r.stdout)

    def test_an_as_member_plist_is_unchanged(self):
        r = self.install("--as-member", "gh-watch")
        d = self.receiver_plist(r.stdout)
        self.assertIn("--as-member", d["ProgramArguments"])
        self.assertNotIn("GH_WATCH_IDENTITY_FILE", d["EnvironmentVariables"])

    def test_refusals(self):
        cases = [(["--identity-file", self.ident, "--as-member", "gh-watch"], "mutually exclusive"),
                 (["--identity-file", os.path.join(self.t, "nope")], "cannot read"),
                 (["--identity-file", "keys/bundle.json"], "absolute path")]
        for args, why in cases:
            r = self.install(*args)
            self.assertEqual(r.returncode, 2, args)
            self.assertIn(why, r.stderr)
            self.assertNotIn(TOKEN, r.stdout + r.stderr)
        os.chmod(self.ident, 0o644)
        r = self.install("--identity-file", self.ident)
        self.assertEqual((r.returncode, "mode 0600" in r.stderr, r.stdout), (2, True, ""))
        os.chmod(self.ident, 0o600)
        link = os.path.join(self.t, "link.json")
        os.symlink(self.ident, link)
        self.assertIn("symlink", self.install("--identity-file", link).stderr)
        repo = os.path.join(self.t, "repo")
        os.makedirs(os.path.join(repo, ".git"))
        inside = os.path.join(repo, "bundle.json")
        with open(inside, "w") as f:
            f.write(TOKEN)
        os.chmod(inside, 0o600)
        self.assertIn("git repository", self.install("--identity-file", inside).stderr)
        under = os.path.join(self.t, ".claude", "bundle.json")
        os.makedirs(os.path.dirname(under))
        with open(under, "w") as f:
            f.write(TOKEN)
        os.chmod(under, 0o600)
        self.assertIn("~/.claude", self.install("--identity-file", under).stderr)

    def test_an_identity_file_without_a_klatch_binary_is_refused(self):
        r = subprocess.run([LAUNCHER, "install-launchd", "--out-dir", os.path.join(self.t, "state"),
                            "--identity-file", self.ident], env=self.env, capture_output=True, text=True, timeout=30)
        self.assertEqual(r.returncode, 2)
        self.assertIn("need --klatch-bin", r.stderr)


if __name__ == "__main__":
    unittest.main()
