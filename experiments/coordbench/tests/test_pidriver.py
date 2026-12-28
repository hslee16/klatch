"""pidriver.py (#3082): the Pi/omp team driver on a local OpenAI-compatible server, with scripted fake harness processes
and the fake model server. No model, no spend."""
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

import pidriver  # noqa: E402

SERVER = os.path.join(os.path.dirname(HERE), "fake_model_server.py")
FAKE = os.path.join(HERE, "fake_pi_harness.py")
SOLUTION = os.path.join(os.path.dirname(HERE), "fixtures", "onefile", "reference", "onefile", "core.py")
KLATCH_BIN = os.environ.get("KLATCH_BIN")
NEEDS_BIN = unittest.skipUnless(KLATCH_BIN and os.path.exists(KLATCH_BIN or ""),
                                "KLATCH_BIN is unset: build klatch (cargo build -p klatch --locked) and set KLATCH_BIN "
                                "to the binary to run these tests")
USAGE = {"prompt_tokens": 100, "completion_tokens": 10}


def bash(command):
    return {"tool_calls": [{"name": "bash", "arguments": {"command": command}}], "usage": USAGE}


DONE = {"text": "done", "usage": USAGE}


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = os.path.realpath(tmp.name)
        self.run_dir = os.path.join(self.tmp, "run")

    def server(self, conversations):
        path = os.path.join(self.tmp, "script.json")
        with open(path, "w") as f:
            json.dump({"model": "fake-model", "conversations": [{"match": m, "turns": t} for m, t in conversations]}, f)
        p = subprocess.Popen([sys.executable, SERVER, "--script", path], stdout=subprocess.PIPE, text=True)
        self.addCleanup(lambda: (p.terminate(), p.wait(timeout=10), p.stdout.close()))
        return "http://127.0.0.1:%d/v1" % json.loads(p.stdout.readline())["port"], p.pid

    def drive(self, arm, conversations, workers=4, **more):
        url, server_pid = self.server(conversations)
        argv = ["--harness", more.pop("harness", "omp"), "--harness-bin", FAKE, "--arm", arm, "--base-url", url,
                "--model", "fake-model", "--server-flags", "-c 8192 --parallel 4", "--run-dir", self.run_dir,
                "--workers", str(workers), "--server-pid", str(server_pid)]
        if "fixture" not in more:
            argv += ["--task", "Do your part."]
        for k, v in more.items():
            argv += ["--" + k.replace("_", "-"), str(v)]
        if arm != "B0":
            argv += ["--klatch-bin", KLATCH_BIN]
        code = pidriver.main(argv)
        with open(os.path.join(self.run_dir, "record.json")) as f:
            return code, json.load(f)

    def seen(self):
        work = os.path.join(self.run_dir, "work")
        out = []
        for name in sorted(os.listdir(work)):
            if name.startswith("seen-"):
                with open(os.path.join(work, name)) as f:
                    out.append(json.load(f))
        return out


class B0(Case):
    def test_workers_finish_and_the_record_names_the_arm_model_and_server_flags(self):
        convs = [("You are w%d." % i, [bash("echo %d > f%d" % (i, i)), DONE]) for i in (1, 2)]
        code, r = self.drive("B0", convs, workers=2)
        self.assertEqual(code, 0, r)
        self.assertEqual((r["arm"], r["model"], r["server_flags"]), ("B0", "fake-model", "-c 8192 --parallel 4"))
        self.assertEqual([w["status"] for w in r["workers"]], ["finished", "finished"])
        self.assertEqual(r["cost_unit"], "ktoken")
        self.assertEqual(r["tokens_total"], 2 * 2 * 110)
        self.assertNotIn("usd", json.dumps(r).lower())
        self.assertEqual(sorted(os.listdir(os.path.join(self.run_dir, "work")))[:2], [".git", "f1"])
        self.assertEqual([s["klatch_env"] for s in self.seen()], [[], []])
        self.assertEqual(len({w["pid"] for w in r["workers"]}), 2)

    def test_a_killed_worker_is_recorded_and_the_run_says_so(self):
        convs = [("You are w1.", [bash("kill -9 $PPID"), DONE]), ("You are w2.", [DONE])]
        code, r = self.drive("B0", convs, workers=2)
        self.assertEqual(code, 1)
        self.assertEqual([(w["status"], w["exit_code"]) for w in r["workers"]], [("killed", -9), ("finished", 0)])

    def test_the_time_limit_ends_the_cell_and_leaves_no_process(self):
        mark = os.path.join(self.tmp, "child")
        convs = [("You are w1.", [bash("sleep 60 & echo $! > %s; wait" % mark), DONE]),
                 ("You are w2.", [bash("sleep 60 >/dev/null 2>&1 & echo $! > %s2" % mark), DONE])]
        code, r = self.drive("B0", convs, workers=2, time_limit=4)
        self.assertEqual(code, 1)
        self.assertEqual([w["status"] for w in r["workers"]], ["timeout", "finished"])
        time.sleep(0.2)
        for path in (mark, mark + "2"):
            with open(path) as f:
                self.assertFalse(alive(int(f.read())), path)

    def test_max_parallel_runs_one_worker_at_a_time(self):
        lock = os.path.join(self.tmp, "one")
        step = bash("mkdir %s || echo x >> overlap; sleep 0.3; rmdir %s" % (lock, lock))
        convs = [("You are w%d." % i, [step, DONE]) for i in (1, 2, 3)]
        code, r = self.drive("B0", convs, workers=3, max_parallel=1)
        self.assertEqual(code, 0, r)
        self.assertNotIn("overlap", os.listdir(os.path.join(self.run_dir, "work")))


class Fixtures(Case):
    """A fixture's tasks and hidden check in the one shared tree (#3082)."""

    def test_the_hidden_check_counts_the_units_passed_and_per_ktoken(self):
        convs = [("You are w1.", [bash("cp %s onefile/core.py" % SOLUTION), DONE]), ("You are w2.", [DONE]),
                 ("You are w3.", [DONE])]
        code, r = self.drive("B0", convs, workers=3, fixture="onefile")
        self.assertEqual(code, 0, r)
        self.assertEqual(r["fixture"]["name"], "onefile")
        self.assertEqual(len(r["fixture"]["checker_sha256"]), 64)
        self.assertGreater(r["units_total"], 0)
        self.assertEqual(r["units_completed"], r["units_total"], r["outcome_checks"])
        self.assertAlmostEqual(r["units_per_ktoken"], r["units_total"] / (r["tokens_total"] / 1000.0))
        self.assertIsNone(r["checker_error"])
        self.assertIn("Add an option `timeout`", self.seen()[0]["argv"][-1] + self.seen()[1]["argv"][-1]
                      + self.seen()[2]["argv"][-1])

    def test_work_not_done_is_not_counted(self):
        convs = [("You are w%d." % i, [DONE]) for i in (1, 2, 3)]
        code, r = self.drive("B0", convs, workers=3, fixture="onefile")
        self.assertEqual(code, 0, r)
        self.assertLess(r["units_completed"], r["units_total"])

    def test_the_worker_count_is_the_fixtures_task_count(self):
        with self.assertRaises(SystemExit):
            self.drive("B0", [], workers=2, fixture="onefile")
        self.assertFalse(os.path.exists(self.run_dir))

    def test_a_fixture_with_no_shared_tree_is_refused(self):
        with self.assertRaises(SystemExit):
            self.drive("B0", [], workers=3, fixture="chain")
        self.assertFalse(os.path.exists(self.run_dir))


class Canary(unittest.TestCase):
    def test_counting_the_server_as_a_cell_fails(self):
        self.assertEqual(pidriver.count_cells([11, 12], server_pid=99, workers=2), 2)
        with self.assertRaises(pidriver.CanaryError):
            pidriver.count_cells([11, 12, 99], server_pid=99, workers=2)
        with self.assertRaises(pidriver.CanaryError):
            pidriver.count_cells([11], server_pid=99, workers=2)

    def test_the_tokens_of_a_log_with_no_usage_are_unknown_not_zero(self):
        self.assertIsNone(pidriver.tokens_of(['{"type":"session"}', "not json"]))

    def test_a_loaded_machine_is_refused_before_anything_starts(self):
        with tempfile.TemporaryDirectory() as tmp:
            run_dir = os.path.join(tmp, "r")
            with self.assertRaises(SystemExit):
                pidriver.main(["--harness", "omp", "--harness-bin", FAKE, "--arm", "B0", "--base-url", "http://x/v1",
                               "--model", "m", "--run-dir", run_dir, "--task", "t", "--max-load", "-1"])
            self.assertFalse(os.path.exists(run_dir))

    def test_k_mcp_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(SystemExit):
                pidriver.main(["--harness", "omp", "--harness-bin", FAKE, "--arm", "K-mcp", "--base-url", "http://x/v1",
                               "--model", "m", "--run-dir", os.path.join(tmp, "r"), "--task", "t"])


@NEEDS_BIN
class Klatch(Case):
    def klatch(self, *args):
        env = {"PATH": os.environ["PATH"], "HOME": self.tmp, "KLATCH_NAME": "bench",
               "KLATCH_HOME": os.path.join(self.run_dir, "klatch"), "KLATCH_KEY_DIR": os.path.join(self.run_dir, "keys")}
        return subprocess.run([KLATCH_BIN, *args], env=env, capture_output=True, text=True, check=True).stdout

    def test_four_k_cli_workers_claim_disjoint_scopes_and_finish(self):
        convs = [("You are w%d." % i, [bash('"$KLATCH_BIN" claim lobby src/s%d' % i), DONE]) for i in (1, 2, 3, 4)]
        code, r = self.drive("K-cli", convs)
        self.assertEqual(code, 0, r)
        claims = self.klatch("claims", "lobby")
        for i in (1, 2, 3, 4):
            self.assertRegex(claims, r"src/s%d\b.*\bw%d\b|\bw%d\b.*src/s%d\b" % (i, i, i, i))
        self.assertIn("klatch claim ROOM", self.seen()[0]["argv"][-1])
        self.assertEqual(len(r["recipe_sha256"]), 64)
        self.assertEqual(len(r["klatch"]["binary_sha256"]), 64)
        for w in r["workers"]:
            self.assertFalse(alive(w["pid"]))

    def test_k_ext_loads_the_installed_extension(self):
        code, r = self.drive("K-ext", [("You are w1.", [DONE])], workers=1, harness="pi")
        self.assertEqual(code, 0, r)
        seen = self.seen()[0]
        self.assertTrue(seen["extension_exists"], seen["argv"])
        self.assertNotIn("klatch claim ROOM", seen["argv"][-1])
        self.assertIn("KLATCH_NAME", seen["klatch_env"])


if __name__ == "__main__":
    unittest.main()
