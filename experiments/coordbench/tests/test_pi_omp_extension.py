"""The klatch extension for Pi and omp, part 1 (#3077): identity and the convention text. No model, no real klatch.

Two kinds of test. Unit tests load clients/harness/pi-omp/klatch.ts under Node with a fake harness object and a fake
`klatch` script that logs its arguments. Live tests run a real `pi` or `omp` (skipped when not installed) against the
scripted fake model server of #3075 and check what its first request carries."""
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest

from helpers import BENCH
import test_fake_model_server_harness as H

ROOT = os.path.dirname(os.path.dirname(BENCH))
EXT = os.path.join(ROOT, "clients", "harness", "pi-omp", "klatch.ts")
CONVENTION = "[klatch convention v2] You share the room with others. UNIQUE-CONVENTION-MARK"

FAKE_KLATCH = """#!/bin/sh
echo "$*" >> "$FAKE_KLATCH_LOG"
case "$1" in
  convention) echo "%s" ;;
esac
exit 0
""" % CONVENTION

NODE_DRIVER = r"""
const mod = await import("file://" + process.argv[1]);
const handlers = {};
const pi = { on: (n, h) => { handlers[n] = h; } };
mod.default(pi);
const out = { registered: Object.keys(handlers) };
const scenario = JSON.parse(process.argv[2]);
if (handlers.session_start) await handlers.session_start(scenario.start);
if (scenario.prompt === "omp" && handlers.before_agent_start) {
  const e = { systemPrompt: ["base"] };
  const r1 = await handlers.before_agent_start(e);
  const e2 = { systemPrompt: r1 ? r1.systemPrompt : e.systemPrompt };
  const r2 = await handlers.before_agent_start(e2);
  out.omp = { first: r1 ? r1.systemPrompt : null, second: r2 ? r2.systemPrompt : null };
}
if (scenario.prompt === "pi" && handlers.before_agent_start) {
  const e = { systemPrompt: "base", systemPromptOptions: { sections: {} } };
  await handlers.before_agent_start(e);
  await handlers.before_agent_start(e);
  out.pi = e.systemPromptOptions.sections;
}
console.log(JSON.stringify(out));
"""


def lines(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        return f.read().splitlines()


def write_fake_klatch(directory):
    path = os.path.join(directory, "fake-klatch")
    with open(path, "w") as f:
        f.write(FAKE_KLATCH)
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
    return path


class Unit(unittest.TestCase):
    def setUp(self):
        if not shutil.which("node"):
            self.skipTest("node is not installed")
        self.tmp = tempfile.TemporaryDirectory()
        self.bin = write_fake_klatch(self.tmp.name)
        self.log = os.path.join(self.tmp.name, "calls.log")

    def tearDown(self):
        self.tmp.cleanup()

    def drive(self, scenario, **env):
        e = {"PATH": os.environ["PATH"], "FAKE_KLATCH_LOG": self.log}
        e.update(env)
        r = subprocess.run(["node", "--input-type=module", "-e", NODE_DRIVER, EXT, json.dumps(scenario)],
                           env=e, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        calls = lines(self.log)
        return json.loads(r.stdout.strip().splitlines()[-1]), calls, r.stderr

    def test_inert_without_a_member_name(self):
        out, calls, _ = self.drive({"start": {"reason": "startup"}, "prompt": "omp"}, KLATCH_BIN=self.bin)
        self.assertEqual(out["registered"], [])
        self.assertEqual(calls, [])

    def test_a_fresh_start_joins_reads_the_convention_and_posts_working_once(self):
        _, calls, _ = self.drive({"start": {"reason": "startup"}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                                 KLATCH_ROOM="team", KLATCH_TASK="fix the parser")
        self.assertEqual(calls[0], "join team")
        self.assertTrue(calls[1].startswith("convention --name w1 --room team"))
        self.assertEqual([c for c in calls if c.startswith("post ")], ["post team working: fix the parser"])

    def test_a_resumed_session_does_not_post_working_again(self):
        _, calls, _ = self.drive({"start": {"reason": "resume"}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                                 KLATCH_ROOM="team", KLATCH_TASK="fix the parser")
        self.assertEqual([c for c in calls if c.startswith("post ")], [])
        self.assertTrue(any(c.startswith("convention") for c in calls), "a resumed session still needs the convention")

    def test_omp_gets_the_convention_appended_once_and_the_base_prompt_kept(self):
        out, _, _ = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin)
        self.assertEqual(out["omp"]["first"], ["base", CONVENTION])
        self.assertIsNone(out["omp"]["second"], "a second prompt must not append it again")

    def test_pi_gets_the_convention_as_one_named_section(self):
        out, _, _ = self.drive({"start": {}, "prompt": "pi"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin)
        self.assertEqual(out["pi"], {"klatch": CONVENTION})

    def test_with_klatch_missing_it_prints_one_line_and_changes_nothing(self):
        out, _, err = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1",
                                 KLATCH_BIN=os.path.join(self.tmp.name, "nowhere"))
        self.assertIsNone(out["omp"]["first"])
        self.assertEqual(len([l for l in err.splitlines() if l.startswith("klatch:")]), 1)


class Live(H.HarnessCase):
    """A real harness with the extension loaded: the first model request carries the convention exactly once."""

    def extra_env(self):
        return {"KLATCH_NAME": "w1", "KLATCH_BIN": self.bin, "FAKE_KLATCH_LOG": self.calls}

    def setUp(self):
        super().setUp()
        self.bin = write_fake_klatch(self.tmp.name)
        self.calls = os.path.join(self.tmp.name, "calls.log")

    def run_with_extension(self, klatch_bin=None):
        env = {"PATH": os.environ["PATH"], "HOME": self.home, "TERM": "dumb"}
        env.update(self.extra_env())
        if klatch_bin:
            env["KLATCH_BIN"] = klatch_bin
        return subprocess.run([self.binary, "-p", "--no-session", "-e", EXT, "--model", "fake/fake-model", "write the file"],
                              cwd=self.work, env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL,
                              timeout=self.LIMIT)

    def system_texts(self):
        return [e["system"] if isinstance(e["system"], str) else json.dumps(e["system"]) for e in self.logged() if not e["aux"]]

    def check_convention_once(self):
        r = self.run_with_extension()
        self.check_session(r)
        first = self.system_texts()[0]
        self.assertEqual(first.count("UNIQUE-CONVENTION-MARK"), 1, first[:600])
        self.assertTrue(any(c.startswith("join ") for c in lines(self.calls)))

    def check_runs_with_klatch_down(self):
        r = self.run_with_extension(klatch_bin=os.path.join(self.tmp.name, "nowhere"))
        self.check_session(r)
        self.assertNotIn("UNIQUE-CONVENTION-MARK", self.system_texts()[0])


class LivePi(Live):
    binary = "pi"
    write_model_file = H.TestPi.write_model_file

    def test_the_first_request_carries_the_convention_once(self):
        self.check_convention_once()

    def test_the_harness_still_runs_with_klatch_down(self):
        self.check_runs_with_klatch_down()


class LiveOmp(Live):
    binary = "omp"
    write_model_file = H.TestOmp.write_model_file

    def test_the_first_request_carries_the_convention_once(self):
        self.check_convention_once()

    def test_the_harness_still_runs_with_klatch_down(self):
        self.check_runs_with_klatch_down()


if __name__ == "__main__":
    unittest.main()
