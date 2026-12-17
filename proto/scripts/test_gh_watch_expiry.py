"""Tests for the credential end in `gh-watch status` (#2864): the receiver asks `klatch credential-end` as the verified
member and records the answer in credential-state.json; status reads only that file.

The bundle is a TEST stand-in (test_gh_watch_identity.py) and klatch is a fake. No real credential is issued, no store
is opened and ~/.klatch is never touched."""
import json
import os
import subprocess
import sys
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import LAUNCHER, ghw  # noqa: E402
import test_gh_watch_identity as identity_tests  # noqa: E402  (a module import, so its tests run once)

STATE = "credential-state.json"


class ExpiryBase(identity_tests.IdentityBase):
    def answering_fake(self, body):
        """A klatch that answers `credential-end` with the shell `body` and succeeds at everything else."""
        fake = os.path.join(self.t, "klatch")
        with open(fake, "w") as f:
            f.write('#!/bin/sh\necho "$* IDENT=${KLATCH_IDENTITY_FILE-unset}" >> "%s"\n'
                    '[ "$1" = credential-end ] || exit 0\n%s\n' % (self.calls, body))
        os.chmod(fake, 0o755)
        return fake

    def asked(self):
        if not os.path.exists(self.calls):
            return []
        with open(self.calls) as f:
            return f.read().splitlines()

    def state_path(self):
        return os.path.join(self.h.out, STATE)

    def state(self):
        with open(self.state_path()) as f:
            return json.load(f)

    def seed(self, data):
        os.makedirs(self.h.out, exist_ok=True)
        with open(self.state_path(), "w") as f:
            f.write(data if isinstance(data, str) else json.dumps(data))

    def status(self):
        env = {"PATH": "/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}
        return subprocess.run([LAUNCHER, "status", "--out-dir", self.h.out, "--port", "1"], env=env,
                              capture_output=True, text=True, timeout=30)

    def credential_lines(self, r):
        return [line for line in r.stdout.splitlines() if "credential" in line]


class ReceiverRecordsTheEnd(ExpiryBase):
    def start_with(self, body, *extra):
        return self.h.start("--klatch-bin", self.answering_fake(body), "--room", "status", "--no-claim",
                            "--identity-file", self.ident, *extra)

    def test_the_end_is_asked_for_as_the_bundle_member_and_recorded_mode_0600(self):
        self.start_with("echo 1900000000")
        self.wait_for(lambda: os.path.exists(self.state_path()), "the credential state")
        self.assertEqual(self.state()["ends"], 1900000000)
        self.assertEqual(os.stat(self.state_path()).st_mode & 0o777, 0o600)
        self.assertEqual(self.asked(), ["credential-end --warn-from IDENT=%s" % self.ident])

    def test_the_warning_start_is_recorded_when_klatch_gives_one(self):
        self.start_with("echo 1900000000 1899000000")
        self.wait_for(lambda: os.path.exists(self.state_path()), "the credential state")
        self.assertEqual((self.state()["ends"], self.state()["warn_from"]), (1900000000, 1899000000))

    def test_a_klatch_without_the_option_is_asked_the_plain_way(self):
        self.start_with('[ "$2" = --warn-from ] && exit 2\necho 1900000000')
        self.wait_for(lambda: os.path.exists(self.state_path()), "the credential state")
        self.assertEqual(self.state()["ends"], 1900000000)
        self.assertNotIn("warn_from", self.state())

    def test_no_live_credential_is_recorded_as_such(self):
        self.start_with("echo none")
        self.wait_for(lambda: os.path.exists(self.state_path()), "the credential state")
        self.assertIsNone(self.state()["ends"])

    def test_a_failed_or_odd_answer_drops_an_old_file_and_the_receiver_still_runs(self):
        for body in ("echo 'error: unrecognized subcommand' >&2; exit 2", "echo tomorrow", "printf ''"):
            self.seed({"ends": 5, "read": 1})
            p, _ = self.start_with(body)
            self.wait_for(lambda: self.asked(), "the question")
            self.wait_for(lambda: not os.path.exists(self.state_path()), "the old file to go")
            self.assertIsNone(p.poll(), body)
            p.kill()
            p.wait(timeout=15)
            os.unlink(self.calls)

    def test_a_typed_name_has_no_credential_to_ask_for_and_an_old_file_goes(self):
        self.seed({"ends": 5, "read": 1})
        self.h.start("--klatch-bin", self.answering_fake("echo 1900000000"), "--room", "status", "--no-claim",
                     "--as-member", "gh-watch")
        self.wait_for(lambda: not os.path.exists(self.state_path()), "the old file to go")
        self.assertEqual(self.asked(), [])

    def test_a_later_failed_read_keeps_the_last_good_end(self):
        self.fake_path = self.answering_fake('[ -e "%s" ] && exit 1\necho 1900000000' % os.path.join(self.t, "broken"))
        sink = ghw.Sink(os.path.join(self.t, "sink"), self.fake_path, None, "status", "INFO",
                        identity_file=self.ident)
        sink.read_credential_end()
        open(os.path.join(self.t, "broken"), "w").close()
        sink.read_credential_end()
        with open(os.path.join(self.t, "sink", STATE)) as f:
            self.assertEqual(json.load(f)["ends"], 1900000000)
        os.close(sink.fd)


class StatusShowsTheEnd(ExpiryBase):
    def test_no_file_means_no_line(self):
        self.assertEqual(self.credential_lines(self.status()), [])

    def test_a_damaged_file_means_no_line_and_the_exit_code_stands(self):
        for data in ("{", "[]", json.dumps({"ends": "soon"}), json.dumps({"ends": True, "read": 1}),
                     json.dumps({"ends": 1e999, "read": 1})):
            self.seed(data)
            r = self.status()
            self.assertEqual((self.credential_lines(r), r.returncode), ([], 3), data)
            self.assertNotIn("Traceback", r.stderr, data)

    def test_the_time_left_is_shown_with_no_warning_above_a_day(self):
        self.seed({"ends": time.time() + 5 * 86400 + 3 * 3600 + 150, "read": time.time() - 60})
        r = self.status()
        lines = self.credential_lines(r)
        self.assertEqual(len(lines), 1, r.stdout)
        self.assertRegex(lines[0], r"^gh-watch credential: ends in 5d 3h \(read 6\d s ago\)$")
        self.assertEqual(r.returncode, 3)
        self.assertEqual(r.stdout.splitlines()[-1], "gh-watch: receiver down")

    def test_under_a_day_says_to_issue_a_new_one_without_changing_the_exit_code(self):
        self.seed({"ends": time.time() + 5 * 3600 + 150, "read": time.time()})
        r = self.status()
        line = self.credential_lines(r)[0]
        self.assertIn("ends in 5h 2m", line)
        self.assertIn("issue a new bundle", line)
        self.assertNotIn("ALERT", line)
        self.assertEqual(r.returncode, 3)

    def test_a_past_end_and_no_credential_read_as_ended(self):
        self.seed({"ends": time.time() - 10, "read": time.time()})
        self.assertIn("gh-watch credential: ended", self.credential_lines(self.status())[0])
        self.seed({"ends": None, "read": time.time()})
        self.assertIn("gh-watch credential: none live", self.credential_lines(self.status())[0])

    def test_the_recorded_warning_start_decides_the_advice(self):
        now = time.time()
        self.seed({"ends": now + 5 * 3600, "warn_from": now + 3 * 3600, "read": now})
        self.assertNotIn("issue a new bundle", self.credential_lines(self.status())[0])
        self.seed({"ends": now + 3 * 86400, "warn_from": now - 1, "read": now})
        self.assertIn("issue a new bundle", self.credential_lines(self.status())[0])

    def test_an_odd_warning_start_falls_back_to_a_day_and_an_ended_one_is_always_advised(self):
        now = time.time()
        for odd in (None, "soon", True, 1e999, now + 10 * 86400):
            self.seed({"ends": now + 5 * 3600, "warn_from": odd, "read": now})
            self.assertIn("issue a new bundle", self.credential_lines(self.status())[0], odd)
        self.seed({"ends": now - 10, "warn_from": now + 86400, "read": now})
        self.assertIn("ended, issue a new bundle", self.credential_lines(self.status())[0])


COORD_STATE = "coordinator-credential-state.json"


class CoordinatorBase(ExpiryBase):
    def setUp(self):
        super().setUp()
        self.coord = os.path.join(self.t, "keys", "coordinator.bundle")
        self.write_bundle(self.coord)

    def per_member_fake(self):
        """gh-watch's credential ends at 1900000000, the coordinator's at 1800000000."""
        return self.answering_fake('case "$KLATCH_IDENTITY_FILE" in *coordinator.bundle) echo 1800000000 ;; '
                                   '*) echo 1900000000 ;; esac')

    def coord_path(self):
        return os.path.join(self.h.out, COORD_STATE)

    def coord_state(self):
        with open(self.coord_path()) as f:
            return json.load(f)

    def seed_coord(self, data):
        os.makedirs(self.h.out, exist_ok=True)
        with open(self.coord_path(), "w") as f:
            json.dump(data, f)


class ReceiverRecordsTheCoordinatorEnd(CoordinatorBase):
    def start_coord(self, *extra, **kwargs):
        return self.h.start("--klatch-bin", self.per_member_fake(), "--room", "status", "--no-claim", *extra, **kwargs)

    def test_each_end_is_asked_for_with_its_own_bundle_and_recorded_apart(self):
        self.start_coord("--identity-file", self.ident, "--coordinator-identity-file", self.coord)
        self.wait_for(lambda: os.path.exists(self.state_path()) and os.path.exists(self.coord_path()), "both states")
        self.assertEqual((self.state()["ends"], self.coord_state()["ends"]), (1900000000, 1800000000))
        self.assertEqual(os.stat(self.coord_path()).st_mode & 0o777, 0o600)
        self.assertEqual(sorted(self.asked()), sorted(["credential-end --warn-from IDENT=%s" % p
                                                       for p in (self.ident, self.coord)]))

    def test_the_coordinator_bundle_is_never_used_to_post(self):
        _, port = self.start_coord("--identity-file", self.ident, "--coordinator-identity-file", self.coord)
        self.h.post(port, "pull_request", identity_tests.pr(), delivery="c1")
        self.wait_for(lambda: self.recorded() and os.path.exists(self.coord_path()), "the post and the state")
        self.assertEqual([line for line in self.asked() if self.coord in line],
                         ["credential-end --warn-from IDENT=%s" % self.coord])

    def test_the_path_can_come_in_the_environment_and_a_typed_name_receiver_asks_too(self):
        self.start_coord("--as-member", "gh-watch", env={"GH_WATCH_COORDINATOR_IDENTITY_FILE": self.coord})
        self.wait_for(lambda: os.path.exists(self.coord_path()), "the coordinator state")
        self.assertEqual(self.asked(), ["credential-end --warn-from IDENT=%s" % self.coord])

    def test_an_unusable_bundle_drops_the_old_end_says_so_once_and_the_receiver_runs(self):
        self.seed_coord({"ends": 5, "read": 1})
        os.unlink(self.coord)
        p, _ = self.start_coord("--identity-file", self.ident, "--coordinator-identity-file", self.coord)
        self.wait_for(lambda: os.path.exists(self.state_path()), "the gh-watch state")
        self.wait_for(lambda: "coordinator identity file refused" in self.log_text(), "the ALERT")
        self.assertFalse(os.path.exists(self.coord_path()))
        self.assertEqual(self.log_text().count("coordinator identity file refused"), 1)
        self.assertNotIn(self.coord, self.log_text())
        self.assertIsNone(p.poll())

    def test_without_the_option_an_old_coordinator_file_goes(self):
        self.seed_coord({"ends": 5, "read": 1})
        self.start_coord("--identity-file", self.ident)
        self.wait_for(lambda: not os.path.exists(self.coord_path()), "the old file to go")

    def test_the_option_needs_a_klatch_binary(self):
        self.assertIn("--klatch-bin", self.refused("--coordinator-identity-file", self.coord))


class StatusShowsTheCoordinatorEnd(CoordinatorBase):
    def test_it_has_its_own_line(self):
        now = time.time()
        self.seed({"ends": now + 20 * 86400 + 150, "warn_from": now + 17 * 86400, "read": now})
        self.seed_coord({"ends": now + 5 * 3600 + 150, "warn_from": now - 1, "read": now})
        lines = self.credential_lines(self.status())
        self.assertEqual(len(lines), 2, lines)
        self.assertRegex(lines[0], r"^gh-watch credential: ends in 20d 0h \(")
        self.assertRegex(lines[1], r"^coordinator credential: ends in 5h 2m, issue a new bundle ")

    def test_it_shows_alone(self):
        self.seed_coord({"ends": time.time() - 10, "read": time.time()})
        r = self.status()
        self.assertEqual(len(self.credential_lines(r)), 1, r.stdout)
        self.assertTrue(self.credential_lines(r)[0].startswith("coordinator credential: ended"), r.stdout)


class UnitsCarryTheCoordinatorPath(CoordinatorBase):
    def install(self, *extra):
        env = {"PATH": "/usr/bin:/bin", "HOME": self.t, "TMPDIR": self.t}
        return subprocess.run([LAUNCHER, "install-launchd", "--out-dir", self.h.out, *extra], env=env,
                              capture_output=True, text=True, timeout=30)

    def base(self):
        return ["--klatch-bin", self.fake(), "--klatch-home", os.path.join(self.t, "status"), "--room", "status",
                "--identity-file", self.ident]

    def test_plist_and_unit_carry_the_path_in_the_receiver_environment(self):
        for extra in ((), ("--systemd",)):
            r = self.install(*extra, *self.base(), "--coordinator-identity-file", self.coord)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(r.stdout.count(self.coord), 1, r.stdout)
            self.assertIn("GH_WATCH_COORDINATOR_IDENTITY_FILE", r.stdout)

    def test_a_bad_path_or_no_klatch_binary_is_refused(self):
        for args in (self.base() + ["--coordinator-identity-file", self.coord + ".none"],
                     ["--coordinator-identity-file", self.coord]):
            r = self.install(*args)
            self.assertEqual((r.returncode, r.stdout), (2, ""), r.stderr)


if __name__ == "__main__":
    unittest.main()
