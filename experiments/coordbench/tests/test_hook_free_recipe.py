"""The hook-free recipe of INTEGRATION.md section 11 (#3049, Tier 1), followed by fake workers and a real klatch binary.

A worker that is a plain CLI process (no hooks, no MCP, no session file) needs only the shell commands of the recipe:
a shared KLATCH_HOME and KLATCH_KEY_DIR, a KLATCH_NAME of its own, then join, claim, release and wait. Each fake worker
here runs in its own private HOME with a trimmed PATH, as a real harness worker does, and issues no credential. The store
and key directory are temporary (never ~/.klatch). Needs KLATCH_BIN like every K-arm test; without it these skip."""
import os
import subprocess
import tempfile
import threading
import time
import unittest

from helpers import BENCH  # noqa: F401
from test_run_fake import NEEDS_BIN, KLATCH_BIN

ROOM = "team"
WORKERS = ["w1", "w2", "w3", "w4"]


@NEEDS_BIN
class HookFreeRecipe(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        t = self.tmp.name
        self.shared = {"KLATCH_HOME": os.path.join(t, "klatch-home"), "KLATCH_KEY_DIR": os.path.join(t, "keys")}
        os.makedirs(self.shared["KLATCH_HOME"])
        os.makedirs(self.shared["KLATCH_KEY_DIR"], mode=0o700)
        self.procs = []

    def tearDown(self):
        for p in self.procs:
            if p.poll() is None:
                p.kill()
                p.wait()
        self.tmp.cleanup()

    def env(self, name):
        home = os.path.join(self.tmp.name, "home-" + name)
        os.makedirs(home, exist_ok=True)
        e = {"PATH": "/usr/bin:/bin", "HOME": home, "KLATCH_NAME": name}
        e.update(self.shared)
        return e

    def run_as(self, name, *args, timeout=60):
        return subprocess.run([KLATCH_BIN, *args], env=self.env(name), capture_output=True, text=True,
                              stdin=subprocess.DEVNULL, timeout=timeout)

    def test_four_workers_claim_disjoint_scopes(self):
        for w in WORKERS:
            self.assertEqual(self.run_as(w, "join", ROOM).returncode, 0)
        results = {}

        def go(w):
            results[w] = self.run_as(w, "claim", ROOM, "src/%s.rs" % w)

        threads = [threading.Thread(target=go, args=(w,)) for w in WORKERS]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
        for w in WORKERS:
            self.assertEqual(results[w].returncode, 0, results[w].stderr)
            self.assertIn("claimed src/%s.rs" % w, results[w].stdout)

    def test_overlap_is_refused_and_names_the_holder(self):
        for w in ("w1", "w2"):
            self.run_as(w, "join", ROOM)
        self.assertEqual(self.run_as("w1", "claim", ROOM, "src/a.rs").returncode, 0)
        r = self.run_as("w2", "claim", ROOM, "src/a.rs")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("refused", r.stderr)
        self.assertIn("w1", r.stderr)
        # a disjoint scope is still free for the refused worker
        self.assertEqual(self.run_as("w2", "claim", ROOM, "src/b.rs").returncode, 0)

    def test_release_frees_the_scope(self):
        for w in ("w1", "w2"):
            self.run_as(w, "join", ROOM)
        self.run_as("w1", "claim", ROOM, "src/a.rs")
        self.assertEqual(self.run_as("w1", "release", ROOM, "src/a.rs").returncode, 0)
        self.assertEqual(self.run_as("w2", "claim", ROOM, "src/a.rs").returncode, 0)

    def test_lease_expires_when_a_worker_dies(self):
        for w in ("w1", "w2"):
            self.run_as(w, "join", ROOM)
        # the worker claims with a short lease, then is killed without releasing or renewing
        worker = subprocess.Popen(
            [KLATCH_BIN, "claim", ROOM, "src/a.rs", "--ttl", "2"], env=self.env("w1"),
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.procs.append(worker)
        worker.communicate(timeout=60)
        self.assertEqual(worker.returncode, 0)
        refused = self.run_as("w2", "claim", ROOM, "src/a.rs")
        self.assertNotEqual(refused.returncode, 0, "the lease must hold while it is live")
        deadline = time.time() + 15
        while time.time() < deadline:
            r = self.run_as("w2", "claim", ROOM, "src/a.rs")
            if r.returncode == 0:
                return
            time.sleep(0.5)
        self.fail("the lease of a dead worker did not expire: %s" % r.stderr)

    def test_wait_times_out_without_a_credential_or_a_shell_loop(self):
        self.run_as("w1", "join", ROOM)
        r = self.run_as("w1", "wait", ROOM, "--timeout", "1")
        self.assertEqual(r.returncode, 0, r.stderr)


if __name__ == "__main__":
    unittest.main()
