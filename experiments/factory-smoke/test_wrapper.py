"""The claude wrapper for the Orchestrator.inc runs (#118, #1935, SPEC 14.3 step 3).

Uses a fake claude and a fixture pool in a temp directory: no model, no key, no network, no real bundle, no klatch binary.
Run: python3 -I experiments/factory-smoke/test_wrapper.py"""
import os
import shutil
import stat
import subprocess
import tempfile
import threading
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WRAPPER = os.path.join(HERE, "claude-wrapper.sh")
SECRET = "BUNDLE-CONTENT-MUST-NEVER-REACH-THE-AGENT"

FAKE = """#!/bin/sh
echo "IDENTITY=${KLATCH_IDENTITY_FILE-unset}"
for a in "$@"; do echo "ARG=$a"; done
env | grep -c %s || true
"""


class Wrapper(unittest.TestCase):
    def setUp(self):
        self.d = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.d, True)
        self.pool = os.path.join(self.d, "pool")
        self.used = os.path.join(self.d, "used")
        os.makedirs(self.pool)
        self.real = os.path.join(self.d, "real-claude")
        with open(self.real, "w") as f:
            f.write(FAKE % SECRET)
        os.chmod(self.real, 0o755)

    def bundles(self, n):
        for i in range(n):
            p = os.path.join(self.pool, "w-%02d.bundle" % i)
            with open(p, "w") as f:
                f.write(SECRET)
            os.chmod(p, 0o600)

    def run_w(self, *args, session="s1", real=None, extra=None):
        env = {"PATH": "/usr/bin:/bin", "KLATCH_POOL_DIR": self.pool, "KLATCH_USED_DIR": self.used,
               "CLAUDE_REAL": real if real is not None else self.real}
        if session is not None:
            env["AO_SESSION_ID"] = session
        env.update(extra or {})
        return subprocess.run(["/bin/sh", WRAPPER, *args], env=env, capture_output=True, text=True, timeout=20)

    def identity(self, r):
        return [l[9:] for l in r.stdout.splitlines() if l.startswith("IDENTITY=")][0]

    def test_version_and_auth_status_answer_without_the_pool(self):
        for args in (("--version",), ("auth", "status"), ("auth", "status", "--json")):
            t = time.monotonic()
            r = self.run_w(*args, session=None)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertIn("IDENTITY=unset", r.stdout)
            self.assertLess(time.monotonic() - t, 2)
        self.assertFalse(os.path.exists(self.used))

    def test_a_launch_takes_the_first_bundle_and_passes_arguments_unchanged(self):
        self.bundles(3)
        r = self.run_w("--session-id", "abc", "--settings", '{"a": "b c"}', "--append-system-prompt-file", "/x y")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(self.identity(r), os.path.join(self.used, "s1.1.bundle"))
        with open(self.identity(r)) as f:
            self.assertEqual(f.read(), SECRET)
        args = [l[4:] for l in r.stdout.splitlines() if l.startswith("ARG=")]
        self.assertEqual(args, ["--session-id", "abc", "--settings", '{"a": "b c"}', "--append-system-prompt-file", "/x y"])
        self.assertEqual(sorted(os.listdir(self.pool)), ["w-01.bundle", "w-02.bundle"])
        self.assertEqual(stat.S_IMODE(os.stat(self.identity(r)).st_mode), 0o600)

    def test_only_the_path_reaches_the_agent_never_the_contents(self):
        self.bundles(1)
        r = self.run_w("go")
        self.assertNotIn(SECRET, r.stdout + r.stderr)
        self.assertEqual(r.stdout.strip().splitlines()[-1], "0")

    def test_a_restart_of_the_same_session_takes_a_new_bundle(self):
        # the smoke run found the first bundle revoked after the agent exited (SessionEnd), so a relaunch needs a new one
        self.bundles(3)
        first = self.identity(self.run_w("go"))
        again = self.identity(self.run_w("--resume"))
        self.assertNotEqual(first, again)
        self.assertEqual(first, os.path.join(self.used, "s1.1.bundle"))
        self.assertEqual(again, os.path.join(self.used, "s1.2.bundle"))
        self.assertTrue(os.path.exists(first), "the earlier bundle is kept, never reused")
        self.assertEqual(len(os.listdir(self.pool)), 1)

    def test_a_restart_with_an_empty_pool_refuses(self):
        self.bundles(1)
        self.assertEqual(self.run_w("go").returncode, 0)
        r = self.run_w("--resume")
        self.assertEqual(r.returncode, 3)
        self.assertNotIn("IDENTITY=", r.stdout)

    def test_the_launch_log_names_session_launch_and_member_but_never_contents(self):
        self.bundles(2)
        self.run_w("go")
        self.run_w("go")
        with open(os.path.join(self.used, "launches.log")) as f:
            lines = f.read().splitlines()
        self.assertEqual(len(lines), 2)
        self.assertTrue(lines[0].split()[:3] == ["s1", "1", "w-00.bundle"], lines)
        self.assertTrue(lines[1].split()[:3] == ["s1", "2", "w-01.bundle"], lines)
        self.assertNotIn(SECRET, "\n".join(lines))

    def test_the_agent_does_not_see_the_pool_or_the_key_directory(self):
        self.bundles(1)
        probe = os.path.join(self.d, "probe-claude")
        with open(probe, "w") as f:
            f.write("#!/bin/sh\nfor n in KLATCH_KEY_DIR KLATCH_POOL_DIR KLATCH_USED_DIR CLAUDE_REAL KLATCH_HOME; do "
                    "eval v=\\${$n-unset}; echo \"$n=$v\"; done\n")
        os.chmod(probe, 0o755)
        r = self.run_w("go", real=probe, extra={"KLATCH_KEY_DIR": "/keys", "KLATCH_HOME": "/home/x"})
        got = dict(l.split("=", 1) for l in r.stdout.splitlines())
        self.assertEqual(got["KLATCH_KEY_DIR"], "unset")
        self.assertEqual(got["KLATCH_POOL_DIR"], "unset")
        self.assertEqual(got["KLATCH_USED_DIR"], "unset")
        self.assertEqual(got["CLAUDE_REAL"], "unset")
        self.assertEqual(got["KLATCH_HOME"], "/home/x", "the store location stays; the bundle carries the key")

    def test_two_sessions_get_two_bundles(self):
        self.bundles(2)
        a = self.identity(self.run_w("go", session="sa"))
        b = self.identity(self.run_w("go", session="sb"))
        self.assertNotEqual(a, b)

    def test_concurrent_launches_never_share_a_bundle(self):
        self.bundles(2)
        out = {}

        def go(i):
            out[i] = self.run_w("go", session="c%d" % i)

        ts = [threading.Thread(target=go, args=(i,)) for i in range(6)]
        [t.start() for t in ts]
        [t.join() for t in ts]
        ok = [r for r in out.values() if r.returncode == 0]
        refused = [r for r in out.values() if r.returncode == 3]
        self.assertEqual((len(ok), len(refused)), (2, 4), [r.stderr for r in out.values()])
        self.assertEqual(len({self.identity(r) for r in ok}), 2)
        self.assertEqual(os.listdir(self.pool), [])

    def test_an_empty_pool_refuses_and_does_not_start_claude(self):
        r = self.run_w("go")
        self.assertEqual(r.returncode, 3)
        self.assertIn("no unused bundle", r.stderr)
        self.assertNotIn("IDENTITY=", r.stdout)

    def test_an_unsafe_or_missing_session_id_is_refused(self):
        self.bundles(1)
        for sid in (None, "", "../x", "a/b", "a b", "-x"):
            r = self.run_w("go", session=sid)
            self.assertEqual(r.returncode, 2, (sid, r.stderr))
        self.assertEqual(len(os.listdir(self.pool)), 1)

    def test_the_real_claude_must_be_an_absolute_executable(self):
        self.bundles(1)
        for real in ("claude", os.path.join(self.d, "missing"), ""):
            r = self.run_w("go", real=real)
            self.assertEqual(r.returncode, 4, (real, r.stderr))
        self.assertEqual(len(os.listdir(self.pool)), 1)

    def test_pool_and_used_directories_are_required(self):
        r = self.run_w("go", extra={"KLATCH_POOL_DIR": ""})
        self.assertEqual(r.returncode, 4)


class Runbook(unittest.TestCase):
    def test_readme_names_what_a_person_does_and_what_to_record(self):
        text = " ".join(open(os.path.join(HERE, "README.md"), encoding="utf-8").read().split()).lower()
        for w in ("klatch worker issue", "docker", "approval file", "spend cap", "spend limit", "klatch_pool_dir", "ao_session_id",
                  "hooks fire", "klatch --discover", "first-run", "egress", "sha256", "not verified",
                  "do not paste", "fill in", "doppler run", "--only-secrets"):
            self.assertIn(w, text, w)
        self.assertNotIn(chr(0x2014), text)


if __name__ == "__main__":
    unittest.main()
