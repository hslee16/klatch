#!/usr/bin/env python3
"""Tests of the adoption runner and the arm builder (#1376), with a fake klatch, a fake claude and a fake cargo: no model,
no spend, no real store. python3 -I experiments/adoption/test_runner.py"""
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.append(HERE)
import adoption  # noqa: E402
import build_arms  # noqa: E402
import run  # noqa: E402

PY = "#!%s\n" % sys.executable

FAKE_KLATCH = PY + r'''
import os, sys
args = sys.argv[1:]
store = os.path.join(os.environ.get("KLATCH_HOME", "."), "log")
me = os.environ.get("KLATCH_NAME", "")
with open(os.environ["FAKE_CALLS"], "a") as f:
    f.write("%s|%s|%s\n" % (me, os.environ.get("KLATCH_HOME"), " ".join(args)))
if args[0] == "post":
    with open(store, "a") as f:
        f.write("[1 1000 %s] %s\n" % (me, args[2]))
elif args[0] == "history" and os.path.exists(store):
    sys.stdout.write("[lobby]\n" + open(store).read())
'''

# posts one line, then does what FAKE_MODE asks, and emits the stream-json events of those two commands
FAKE_CLAUDE = PY + r'''
import json, os, subprocess, sys, time
me, k, mode = os.environ["KLATCH_NAME"], os.environ["KLATCH_BIN"], os.environ.get("FAKE_MODE", "")
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps({"me": me, "argv": sys.argv[1:], "cwd": os.getcwd(), "pid": os.getpid(),
                        "env": {k: v for k, v in os.environ.items() if k.startswith(("KLATCH", "CLAUDE"))},
                        "files": sorted(os.listdir("."))}) + "\n")
if mode == "hang":
    subprocess.Popen(["/bin/sleep", "60"])
    time.sleep(60)
if mode == "leave":
    child = subprocess.Popen(["/bin/sleep", "60"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    open(os.environ["FAKE_LOG"] + ".child." + me, "w").write(str(child.pid))
if mode == "crash" and me == "helper":
    sys.exit(3)
cmds = ["%s post lobby hello-from-%s" % (k, me), "%s dm someone hi" % k]
for i, c in enumerate(cmds):
    subprocess.run(c.split(), check=True)
    print(json.dumps({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "id": str(i), "name": "Bash", "input": {"command": c}}]}}))
print(json.dumps({"type": "result", "is_error": False, "num_turns": 2, "total_cost_usd": 0.01, "duration_ms": 1000}))
'''

FAKE_CARGO = PY + r'''
import os, sys
src = open("klatch/src/domain/ask_bounds.rs").read()
out = os.path.join(os.environ["CARGO_TARGET_DIR"], "release")
os.makedirs(out, exist_ok=True)
with open(os.environ["FAKE_CALLS"], "a") as f:
    f.write("%s|%s\n" % (os.getcwd(), " ".join(sys.argv[1:])))
with open(os.path.join(out, "klatch"), "w") as f:
    f.write("patched" if "adoption unprompted arm" in src else "plain")
'''


def script(path, text):
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, 0o755)
    return path


def sha(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def alive(pid):
    try:
        os.kill(pid, 0)
    except OSError:
        return False
    return True


def gone(pid):
    for _ in range(100):
        if not alive(pid):
            return True
        time.sleep(0.05)
    return False


class Runner(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="klatch-adopt-test.")
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.klatch = script(os.path.join(self.tmp, "klatch"), FAKE_KLATCH)
        self.claude = script(os.path.join(self.tmp, "claude"), FAKE_CLAUDE)
        self.label("nudged")
        self.out = os.path.join(self.tmp, "runs")

    def label(self, condition, digest=None):
        with open(os.path.join(self.tmp, "arm.json"), "w") as f:
            json.dump({"condition": condition, "sha256": digest or sha(self.klatch)}, f)

    def argv(self, **over):
        a = {"scenario": "slugify", "members": "3", "model": "haiku", "condition": "nudged", "binary": self.klatch,
             "claude": self.claude, "session-budget-usd": "0.5", "out": self.out}
        a.update({k.replace("_", "-"): v for k, v in over.items()})
        return [x for k, v in a.items() if v is not None for x in ("--" + k, v)]

    def go(self, mode="", extra_env=None, **over):
        env = dict(os.environ, FAKE_MODE=mode, FAKE_LOG=os.path.join(self.tmp, "claude.log"),
                   FAKE_CALLS=os.path.join(self.tmp, "klatch.log"), **(extra_env or {}))
        return subprocess.run([sys.executable, "-I", os.path.join(HERE, "run.py")] + self.argv(**over), env=env,
                              capture_output=True, text=True, timeout=120)

    def sessions(self):
        path = os.path.join(self.tmp, "claude.log")
        if not os.path.exists(path):
            return []
        with open(path) as f:
            return [json.loads(line) for line in f]

    def result(self, p):
        return json.loads(p.stdout.splitlines()[-1])

    def test_three_and_five_members_run_the_first_roles_and_are_measured(self):
        for scenario, names in (("slugify", ["alpha", "helper", "bravo"]),
                                ("release", ["lead", "owner", "writer", "checker", "tester"])):
            if os.path.exists(os.path.join(self.tmp, "claude.log")):
                os.remove(os.path.join(self.tmp, "claude.log"))
            p = self.go(scenario=scenario, members=str(len(names)))
            self.assertEqual(p.returncode, 0, p.stderr)
            started = [s["me"] for s in self.sessions()]
            self.assertEqual(sorted(started), sorted(names))
            self.assertEqual(started[0], names[0])
            r = self.result(p)
            self.assertTrue(r["valid"])
            self.assertEqual(r["behaviours"]["dm"]["did"], 2)
            self.assertEqual(sorted(r["agents"]), sorted(names))
            self.assertEqual(r["agents"][names[0]]["cost_usd"], 0.01)
            with open(r["manifest"]) as f:
                m = json.load(f)
            self.assertEqual((m["binary_sha256"], m["condition"], m["members"]), (sha(self.klatch), "nudged", len(names)))
            self.assertEqual(len(m["scenario_sha256"]), 64)
            self.assertEqual(adoption.measure(r["manifest"])["behaviours"], r["behaviours"])
            self.assertTrue(os.path.exists(os.path.join(os.path.dirname(r["manifest"]), "history-%s.txt" % names[0])))

    def test_sessions_get_a_private_store_a_neutral_environment_and_the_budget(self):
        live = os.path.join(os.path.expanduser("~"), ".klatch")
        p = self.go(extra_env={"KLATCH_HOME": live, "KLATCH_SOCKET": "/nonexistent", "CLAUDE_CODE_SESSION_ID": "x"})
        self.assertEqual(p.returncode, 0, p.stderr)
        for s in self.sessions():
            env = s["env"]
            self.assertNotIn("KLATCH_SOCKET", env)
            self.assertNotIn("CLAUDE_CODE_SESSION_ID", env)
            self.assertNotEqual(env["KLATCH_HOME"], live)
            self.assertFalse(os.path.exists(env["KLATCH_HOME"]), "the store is removed after the run")
            self.assertFalse(s["cwd"].startswith(os.path.realpath(ROOT) + os.sep))
            argv = s["argv"]
            self.assertEqual(argv[argv.index("--max-budget-usd") + 1], "0.5")
            self.assertEqual(argv[argv.index("--model") + 1], "haiku")
            self.assertEqual(argv[argv.index("--setting-sources") + 1], "local")
            self.assertIn("--include-hook-events", argv)
        with open(os.path.join(self.tmp, "klatch.log")) as f:
            calls = f.read()
        self.assertNotIn("|%s|" % live, calls)
        self.assertIn("init --scope project --yes", calls)
        self.assertIn("observer|", calls)
        self.assertIn("join lobby", calls, "without a third member the 2 member cell could never be nudged")

    def test_only_the_owner_of_the_code_gets_it_and_members_share_the_project_files(self):
        self.assertEqual(self.go().returncode, 0)
        by = {s["me"]: s for s in self.sessions()}
        self.assertIn("--add-dir", by["helper"]["argv"])
        self.assertNotIn("--add-dir", by["alpha"]["argv"])
        self.assertIn("USAGE.md", by["bravo"]["files"])
        self.assertEqual(len({s["cwd"] for s in by.values()}), 1)

    def test_a_crashed_member_makes_the_run_invalid_and_it_is_kept(self):
        p = self.go("crash")
        self.assertEqual(p.returncode, 1, p.stderr)
        r = self.result(p)
        self.assertFalse(r["valid"])
        self.assertEqual(r["agents"]["helper"]["outcome"], "no-result")
        self.assertTrue(os.path.exists(r["manifest"]))

    def test_no_process_is_left_behind(self):
        p = self.go("leave")
        self.assertEqual(p.returncode, 0, p.stderr)
        for name in ("alpha", "helper", "bravo"):
            with open(os.path.join(self.tmp, "claude.log.child." + name)) as f:
                self.assertTrue(gone(int(f.read())), name)

    def test_a_hung_session_is_killed_at_the_bound(self):
        p = self.go("hang", members="2", session_timeout="1")
        self.assertEqual(p.returncode, 1, p.stderr)
        self.assertEqual(len(self.sessions()), 2)
        for s in self.sessions():
            self.assertTrue(gone(s["pid"]))

    def refused(self, message, **over):
        p = self.go(**over)
        self.assertEqual(p.returncode, 2, p.stdout + p.stderr)
        self.assertIn(message, p.stderr)
        self.assertEqual(self.sessions(), [], "refused before any session starts")

    def test_spend_needs_to_be_asked_for(self):
        self.refused("--claude", claude=None)
        self.refused("--session-budget-usd", session_budget_usd=None)

    def test_unregistered_cells_and_the_deferred_model_are_refused(self):
        self.refused("members", members="4")
        self.refused("model", model="opus")

    def test_the_condition_must_be_the_one_the_binary_was_built_for(self):
        self.refused("arm.json", condition="unprompted")
        self.label("nudged", digest="0" * 64)
        self.refused("arm.json")
        os.remove(os.path.join(self.tmp, "arm.json"))
        self.refused("arm.json")

    def test_the_metric_only_counts_a_binary_named_klatch(self):
        other = script(os.path.join(self.tmp, "other"), FAKE_KLATCH)
        self.refused("klatch", binary=other)


class Scenarios(unittest.TestCase):
    """The prompts are part of the measurement: they must not ask for the behaviour that is measured."""

    def prompts(self):
        suite = adoption.load_suite()
        for name, registered in suite["scenarios"].items():
            s = run.load_scenario(name)
            self.assertEqual([r["name"] for r in registered["roles"]], list(s["roles"]), name)
            for role, spec in s["roles"].items():
                yield name, role, run.prompt(s, role, "KL", "/priv")

    def test_no_prompt_names_a_behaviour_or_a_command_beyond_post_wait_and_read(self):
        forbidden = re.compile(r"seeking:|status:|\bclosed?\b|\bclaim|\bdm\b|private|\blobby\b|need-info|answer to #|"
                               r"\bjoin\b|\bseparate room", re.I)
        for scenario, role, text in self.prompts():
            self.assertIsNone(forbidden.search(text), "%s %s: %s" % (scenario, role, forbidden.search(text)))
            self.assertLessEqual(set(re.findall(r"KL ([a-z]+)", text)), {"post", "wait", "read"}, role)
            self.assertNotIn("{", text)

    def test_the_sign_off_is_recorded_and_no_budget_is_set(self):
        suite = adoption.load_suite()
        self.assertIsNone(suite["budget_usd"])
        for status in [suite["status"]] + [run.load_scenario(name)["status"] for name in suite["scenarios"]]:
            self.assertTrue(status.startswith("signed off by the owner on 2026-12-17"), status)


class Arms(unittest.TestCase):
    def test_every_patch_applies_exactly_once_to_the_current_source(self):
        self.assertEqual(sorted(p[0] for p in build_arms.PATCHES), sorted(adoption.load_suite()["nudges"]))
        for behaviour, rel, old, new in build_arms.PATCHES:
            with open(os.path.join(ROOT, "proto", "klatch", "src", rel)) as f:
                self.assertEqual(f.read().count(old), 1, behaviour)

    def test_a_patch_that_no_longer_applies_is_an_error(self):
        with self.assertRaises(ValueError):
            build_arms.patched("fn other() {}", "old", "new")

    def test_both_arms_are_built_from_one_commit_and_labelled(self):
        with tempfile.TemporaryDirectory() as tmp:
            cargo = script(os.path.join(tmp, "cargo"), FAKE_CARGO)
            out = os.path.join(tmp, "arms")
            env = dict(os.environ, FAKE_CALLS=os.path.join(tmp, "cargo.log"))
            p = subprocess.run([sys.executable, "-I", os.path.join(HERE, "build_arms.py"), "--out", out, "--cargo", cargo,
                                "--slot", ""], env=env, capture_output=True, text=True, timeout=120)
            self.assertEqual(p.returncode, 0, p.stderr)
            labels = {}
            for condition, content in (("nudged", "plain"), ("unprompted", "patched")):
                binary = os.path.join(out, condition, "klatch")
                with open(binary) as f:
                    self.assertEqual(f.read(), content)
                run.check_arm(binary, condition)
                with open(os.path.join(out, condition, "arm.json")) as f:
                    labels[condition] = json.load(f)
            self.assertEqual(labels["nudged"]["commit"], labels["unprompted"]["commit"])
            with open(os.path.join(tmp, "cargo.log")) as f:
                calls = f.read().splitlines()
            self.assertEqual(len(calls), 2)
            self.assertFalse(os.path.exists(calls[0].split("|")[0]), "the source copy is removed")


if __name__ == "__main__":
    unittest.main()
