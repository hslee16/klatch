"""#1532: what `ps -ww` and /proc show of one agent to another. The argv of an agent process must name no other agent's
directory, no agent token and no settings path beyond its own; the settings file is staged at a numbered, non-secret path
that the sandbox denies the agent for reading. Nothing here starts claude or uses a model.

Known and not tested away (see the ticket): an agent's own name stays in its argv; on Linux the environ and cwd of a
same-user process (HOME, TMPDIR, the clone) are readable, and file modes cannot hide them; a separate OS user or a container
per agent is the only fix and needs the owner."""
import json
import os
import sys
import tempfile
import unittest

from helpers import BENCH  # noqa: F401
import drivers
import test_isolation_run as tir

PS_AGENT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "ps_agent.py")
TOKENS = {"a": "1f3a9c07d2e84b56", "b": "9e00c1d7a35b4f28", "c": "5b7d2e91c04a6f83"}


def isos(root):
    j = lambda *p: os.path.join(root, *p)
    out = {}
    for n, (name, tok) in enumerate(TOKENS.items()):
        d = j("scratch", "agents", tok)
        out[name] = {"mode": "sandbox", "root": j("scratch"), "own": [os.path.join(d, x) for x in ("clone", "home", "tmp")],
                     "write": [j("scratch", "origin.git")], "read": [j("bin")], "guard": [j("scratch"), j("logs"), j("repo")],
                     "others": [j("scratch", "agents", t) for k, t in TOKENS.items() if k != name],
                     "settings_dir": d, "stage": j("scratch", "settings"),
                     "settings_path": j("scratch", "settings", "%02d.json" % n)}
    return out


def leaks(argv, tokens=tuple(TOKENS.values())):
    return [(a, t) for a in argv for t in tokens if t in a]


class Argv(unittest.TestCase):
    def setUp(self):
        self.root = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(lambda: __import__("shutil").rmtree(self.root, ignore_errors=True))
        os.makedirs(os.path.join(self.root, "logs"))
        os.makedirs(os.path.join(self.root, "scratch", "settings"))
        self.isos = isos(self.root)
        for tok in TOKENS.values():
            os.makedirs(os.path.join(self.root, "scratch", "agents", tok))
        self.d =drivers.ClaudeDriver("claude", "m", 10, 1.0, "/b/klatch")

    def argv(self, name, arm="K2"):
        return self.d.command(name, arm, "P", "/c", os.path.join(self.root, "logs"), isolation=self.isos[name])[0]

    def test_no_argument_of_any_agent_holds_an_agent_token_or_directory_for_every_arm(self):
        agents = os.path.join(self.root, "scratch", "agents")
        for arm in ("B0", "B1", "K1", "K2", "K3"):
            for name in self.isos:
                argv = self.argv(name, arm)
                self.assertEqual(leaks(argv), [], "%s %s" % (arm, name))
                self.assertFalse([a for a in argv if agents in a], arm)

    def test_the_settings_are_staged_at_a_numbered_path_in_the_staging_directory(self):
        for n, name in enumerate(self.isos):
            argv = self.argv(name)
            path = argv[argv.index("--settings") + 1]
            self.assertEqual(path, os.path.join(self.root, "scratch", "settings", "%02d.json" % n))
            with open(path) as f:
                self.assertTrue(json.load(f)["sandbox"]["enabled"])

    def test_no_agent_sees_the_settings_path_of_another_in_its_own_argv(self):
        for name in self.isos:
            argv = self.argv(name)
            for other, oiso in self.isos.items():
                if other != name:
                    self.assertNotIn(oiso["settings_path"], argv)

    def test_the_staging_directory_is_denied_for_reading_and_never_allowed(self):
        argv = self.argv("a")
        with open(argv[argv.index("--settings") + 1]) as f:
            s = json.load(f)
        stage = "//" + os.path.join(self.root, "scratch", "settings").lstrip("/")
        self.assertIn(stage, s["sandbox"]["filesystem"]["denyRead"])
        self.assertFalse([p for p in s["sandbox"]["filesystem"]["allowRead"] if p.startswith(stage)])
        for tool in ("Read", "Edit"):
            self.assertIn("%s(%s/**)" % (tool, stage), s["permissions"]["deny"])


class PsDriver(drivers.FakeDriver):
    """Runs ps_agent.py with the argv a real claude agent would have after `--`, and keeps what the claude driver built."""
    name = "fake"
    lists_logs = True  # it polls the log directory for its peers' files

    def __init__(self):
        super().__init__(tir.FAKE)
        self.claude = drivers.ClaudeDriver("claude", "m", 10, 1.0, None)
        self.isos, self.claude_argvs = {}, {}

    def command(self, name, arm, prompt, cwd, out_dir, **kw):
        iso = kw["isolation"]
        self.isos[name] = iso
        real, _ = self.claude.command(name, arm, prompt, cwd, out_dir, isolation=iso)
        self.claude_argvs[name] = real
        return [sys.executable, PS_AGENT, "--name", name, "--out", out_dir, "--peers", "a,b", "--"] + real, {}


class PsScan(tir.Base):
    def setUp(self):
        super().setUp()
        self.driver = PsDriver()
        self.run_with(self.driver)
        self.rec = self.record()
        self.logdir = self.rec["artifacts"]["streams"]
        self.seen = {}
        for n in ("a", "b"):
            with open(os.path.join(self.logdir, "%s.ps.json" % n)) as f:
                self.seen[n] = json.load(f)

    def test_the_real_argv_of_each_agent_names_nothing_of_the_others(self):
        self.assertEqual(set(self.driver.claude_argvs), {"a", "b"})
        for name, argv in self.driver.claude_argvs.items():
            iso = self.driver.isos[name]
            toks = [os.path.basename(iso["settings_dir"])] + [os.path.basename(p) for p in iso["others"]]
            self.assertEqual(leaks(argv, toks), [], name)
            self.assertIsNotNone(iso.get("stage"), "the harness gives the driver a staging directory")
            self.assertEqual(os.path.dirname(argv[argv.index("--settings") + 1]), iso["stage"])

    def test_a_ps_and_proc_scan_in_the_run_finds_no_agent_token_or_directory_and_only_numbered_staged_settings_paths(self):
        toks = {n: os.path.basename(i["settings_dir"]) for n, i in self.driver.isos.items()}
        dirs = {n: i["settings_dir"] for n, i in self.driver.isos.items()}
        settings = {n: a[a.index("--settings") + 1] for n, a in self.driver.claude_argvs.items()}
        for n, seen in self.seen.items():
            self.assertTrue(seen["ps"], "ps listed the agents' processes")
            lines = seen["ps"] + seen["proc"]["cmdline"]  # argv only: environ and cwd are the known Linux limit
            for line in lines:
                for tok in toks.values():
                    self.assertNotIn(tok, line)
                for d in dirs.values():
                    self.assertNotIn(d, line)
                for k, p in settings.items():  # a peer's numbered settings path is visible; it is in the denied staging directory
                    if k != n and p in line:
                        self.assertEqual(os.path.dirname(p), self.driver.isos[n]["stage"])
                        self.assertRegex(os.path.basename(p), r"^\d\d\.json$")

    def test_the_ps_call_is_a_scan_violation_and_makes_the_run_invalid(self):
        self.assertFalse(self.rec["valid"])
        self.assertIn("isolation violation (SPEC 11)", self.rec["notes"])
        viol = self.rec["isolation"]["violations"]
        self.assertEqual({v["agent"] for v in viol}, {"a", "b"})
        self.assertTrue([v for v in viol if "ps -Aww" in v["text"]])


if __name__ == "__main__":
    unittest.main()
