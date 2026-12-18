"""A real coding-agent harness runs a session against the scripted fake model server (#3075). Each test skips with a
message when its harness is not installed (as the K-arm tests skip without KLATCH_BIN), so CI without pi or omp is
unaffected. The harness runs in a private HOME in a temp directory with a model file that points only at the fake server on
loopback: no model, no key, no network, nothing of the user's own configuration is read or written."""
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import unittest

from helpers import BENCH

SERVER = os.path.join(BENCH, "fake_model_server.py")
SCRIPT = {"model": "fake-model", "aux": {"text": "ok"}, "default": [
    {"tool_calls": [{"name": "bash", "arguments": {"command": "echo hello-from-fake-model > out.txt"}}]},
    {"text": "done"}]}


class HarnessCase(unittest.TestCase):
    binary = None
    LIMIT = 90

    def setUp(self):
        if not shutil.which(self.binary):
            self.skipTest("%s is not installed" % self.binary)
        self.tmp = tempfile.TemporaryDirectory()
        self.home = os.path.join(self.tmp.name, "home")
        self.work = os.path.join(self.tmp.name, "work")
        os.makedirs(self.work)
        script = os.path.join(self.tmp.name, "script.json")
        with open(script, "w") as f:
            json.dump(SCRIPT, f)
        self.log = os.path.join(self.tmp.name, "requests.jsonl")
        self.server = subprocess.Popen([sys.executable, "-I", SERVER, "--script", script, "--log", self.log],
                                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.port = json.loads(self.server.stdout.readline())["port"]
        self.write_model_file("http://127.0.0.1:%d/v1" % self.port)

    def tearDown(self):
        if self.server.poll() is None:
            self.server.send_signal(signal.SIGKILL)
            self.server.wait(timeout=10)
        self.server.stdout.close()
        self.server.stderr.close()
        self.tmp.cleanup()

    def run_harness(self, *args):
        env = {"PATH": os.environ["PATH"], "HOME": self.home, "TERM": "dumb"}
        # stdin is closed on purpose: omp -p reads a piped stdin as part of the prompt and waits for its end
        return subprocess.run([self.binary, *args], cwd=self.work, env=env, capture_output=True, text=True,
                              stdin=subprocess.DEVNULL, timeout=self.LIMIT)

    def logged(self):
        with open(self.log) as f:
            return [json.loads(line) for line in f if line.strip()]

    def check_session(self, result):
        self.assertEqual(result.returncode, 0, result.stderr[-800:])
        with open(os.path.join(self.work, "out.txt")) as f:
            self.assertEqual(f.read().strip(), "hello-from-fake-model")
        entries = [e for e in self.logged() if not e["aux"]]
        self.assertEqual([e["turn"] for e in entries], [0, 1])
        self.assertIn("bash", entries[0]["tools"])
        self.assertTrue(entries[0]["system"])
        self.assertEqual(entries[1]["messages"][-1]["role"], "tool")


class TestPi(HarnessCase):
    binary = "pi"

    def write_model_file(self, base):
        os.makedirs(os.path.join(self.home, ".pi", "agent"))
        with open(os.path.join(self.home, ".pi", "agent", "models.json"), "w") as f:
            json.dump({"providers": {"fake": {"baseUrl": base, "api": "openai-completions", "apiKey": "dummy",
                                               "models": [{"id": "fake-model"}]}}}, f)

    def test_a_pi_session_runs_the_scripted_tool_call_and_finishes(self):
        self.check_session(self.run_harness("-p", "--no-session", "--model", "fake/fake-model", "write the file"))


class TestOmp(HarnessCase):
    binary = "omp"

    def write_model_file(self, base):
        os.makedirs(os.path.join(self.home, ".omp", "agent"))
        with open(os.path.join(self.home, ".omp", "agent", "models.yml"), "w") as f:
            f.write("providers:\n  fake:\n    baseUrl: %s\n    api: openai-completions\n    apiKey: dummy\n"
                    "    models:\n      - id: fake-model\n" % base)

    def test_an_omp_session_runs_the_scripted_tool_call_and_finishes(self):
        self.check_session(self.run_harness("-p", "--no-session", "--model", "fake/fake-model", "write the file"))

    def test_omp_startup_probes_are_answered_as_aux_and_leave_the_script_alone(self):
        self.run_harness("-p", "--no-session", "--model", "fake/fake-model", "write the file")
        aux = [e for e in self.logged() if e["aux"]]
        self.assertTrue(aux, "omp sent no tool-less request, so this test no longer shows what aux is for")
        self.assertTrue(all(not e["tools"] for e in aux))


if __name__ == "__main__":
    unittest.main()
