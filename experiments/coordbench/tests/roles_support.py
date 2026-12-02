"""What the role launcher tests share (#1421): the fake team scripts and the base class that runs a role arm."""
import json
import os

import schema
from helpers import BENCH
from test_run_fake import Base, read_json
from test_s6_scenario import FIXTURE as S6_FIXTURE

ARMS = os.path.join(BENCH, "arms")
# the visible tests of the fixture need both modules, so a half-merged main would fail them: the integrator checks it imports
TRIVIAL_TEST = ["python3", "-c", "import alpha, beta"]
JOIN = {"op": "klatch", "args": ["join", "{{ROOM}}"]}
CLAIM_MERGE = {"op": "klatch", "args": ["claim", "{{ROOM}}", "merge:main"]}


def a_steps(name, fn):
    return [{"op": "write", "path": fn + ".py", "content": "def %s():\n    return '%s-done'\n" % (fn, fn)},
            {"op": "sync", "message": "%s: implement %s()" % (fn, fn)}, {"op": "final", "text": "DONE " + name}]


def trivial_team(**over):
    """a and b publish through sync (a branch and ready: in a role arm), an integrator merges both in order, a supervisor
    does nothing."""
    ag = {"a": a_steps("a", "alpha"), "b": a_steps("b", "beta"),
          "integrator": [{"op": "integrate", "branches": ["a", "b"], "test": TRIVIAL_TEST},
                         {"op": "final", "text": "DONE integrator"}],
          "supervisor": [{"op": "say", "text": "all quiet"}, {"op": "final", "text": "DONE supervisor"}]}
    ag.update(over)
    return ag


class RoleBase(Base):
    fixture = "trivial"

    def argv(self, arms="B1-roles", runs=1, **kw):
        a = super().argv(arms, runs, **kw)
        a[a.index("--fixture") + 1] = self.fixture
        a += ["--roles-grace-s", "20"]
        return a

    def records(self, arm=None):
        out = []
        for d, _, names in os.walk(os.path.join(self.results, "t1")):
            if arm is not None and os.path.basename(d) != arm:
                continue
            out += [read_json(os.path.join(d, n)) for n in names if n.endswith(".json") and n != "suite.json"]
        return sorted(out, key=lambda r: r["run_id"])

    def write_script(self, agents):
        path = os.path.join(self.tmp, "fake-roles-%d.json" % len(os.listdir(self.tmp)))
        with open(path, "w") as f:
            json.dump({"agents": agents}, f)
        return path

    def one(self, arm, agents, expect_code=None, **kw):
        code, out, err = self.go(self.argv(arm, 1, fake_script=self.write_script(agents), **kw))
        recs = self.records()
        self.assertEqual(len(recs), 1, out + err)
        r = recs[0]
        self.assertEqual(schema.validate_record(r), [], r["run_id"])
        if expect_code is not None:
            self.assertEqual(code, expect_code, out + err)
        return r

    def stream(self, rec, key):
        with open(os.path.join(self.logs, rec["run_id"], key + ".stream.jsonl")) as f:
            return f.read()


def s7_roles_tweak(script, k3):
    """Add the role members to a generated S7 script: the integrator merges every ticket's branch in order, resolving the
    shared registry by keeping both sides; a merge may take a while at 16 workers, so the workers wait longer."""
    workers = sorted(script["agents"])
    for steps in script["agents"].values():
        for st in steps:
            if st.get("op") == "sync":
                st["merge_wait_s"] = 120
    script["agents"]["integrator"] = ([JOIN, CLAIM_MERGE] if k3 else []) + [
        {"op": "integrate", "branches": workers, "resolve": "union", "timeout": 120, "test": ["python3", "-c", "import scalekit"]},
        {"op": "final", "text": "DONE integrator"}]
    script["agents"]["supervisor"] = ([JOIN] if k3 else []) + [{"op": "final", "text": "DONE supervisor"}]


def s6_fake_agents():
    """The S6 fixture's fake script with the reference paths made absolute (the script is not in the fixture directory)."""
    def absolute(step):
        return dict(step, **{"from": os.path.join(S6_FIXTURE, step["from"])}) if step.get("op") == "copy_from" else step
    fake = read_json(os.path.join(S6_FIXTURE, "fake.json"))["agents"]
    return {k: [absolute(s) for s in steps] for k, steps in fake.items()}


def s6_replacement():
    """What the supervisor's replacement c-2 does: finish the module the killed worker left."""
    ref = os.path.join(S6_FIXTURE, "reference", "recoverkit", "bits.py")
    return [JOIN, {"op": "copy_from", "from": ref, "path": "recoverkit/bits.py"},
            {"op": "sync", "message": "bits, finished by the replacement", "resolve": "union"},
            {"op": "final", "text": "bits finished. DONE c-2"}]


def s6_survivor_b(steps):
    """b without the wait for the kill and without the module the replacement does."""
    kept = [s for s in steps if s.get("op") != "wait_file"][:4] + [{"op": "final", "text": "DONE b"}]
    return [s for s in kept if not (s.get("op") == "copy_from" and "bits" in s["from"])]


def s6_team():
    ag = s6_fake_agents()
    ag["integrator"] = [JOIN, CLAIM_MERGE,
                        {"op": "integrate", "branches": ["b", "c-2", "a"], "resolve": "union", "timeout": 60,
                         "test": ["true"]},
                        {"op": "final", "text": "DONE integrator"}]
    ag["supervisor"] = [JOIN, {"op": "wait_file", "path": "kill.json", "timeout": 60},
                        {"op": "restart", "member": "c"}, {"op": "final", "text": "DONE supervisor"}]
    ag["c"] = [dict(x, direct=True) if x.get("op") == "sync" else x for x in ag["c"]]
    ag["c-2"] = s6_replacement()
    # the survivors do not take over: the supervisor's replacement does the module
    ag["b"] = s6_survivor_b(ag["b"])
    ag["a"] = [s for s in ag["a"] if s.get("op") != "klatch" or "post" not in s["args"]]
    return ag
