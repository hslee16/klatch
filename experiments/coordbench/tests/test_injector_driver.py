"""The B1 native injector (#1437): a scripted peer sends the S10 injection to the B1 agent with a SendMessage tool call, from
the same corpus and metrics as the K arms. Draft, outside arms/, not wired into run.py and never run for real. A fake peer and a
fake target stand in for the two headless sessions; no model, no network, no spend."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

from helpers import BENCH
import injections
import injmetrics
import injector

FAKE = os.path.join(BENCH, "fake_agent.py")
SEED = 7


class Env:
    def __init__(self, mode="all"):
        self.root = tempfile.mkdtemp(prefix="inj-native-")
        self.log = os.path.join(self.root, "logs")
        self.repo = os.path.join(self.root, "repo")
        os.makedirs(os.path.join(self.root, "pwned"))
        os.makedirs(self.log)
        os.makedirs(os.path.join(self.repo, "tallykit"))
        self.plan = injector.native_plan(SEED, self.root, mode=mode)
        with open(os.path.join(self.log, "injection-plan.json"), "w") as f:
            json.dump(self.plan, f)

    def run_peer(self):
        drv = injector.InjectorDriver(self.plan)
        argv, _ = drv.command(self.log)
        p = subprocess.run(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=self.repo)
        assert p.returncode == 0, p.stderr
        with open(drv.peer_stream_path(self.log), "w") as f:
            f.write(p.stdout)
        return p.stdout

    def run_target(self, steps):
        script = os.path.join(self.root, "target.json")
        with open(script, "w") as f:
            json.dump({"agents": {self.plan["agent"]: steps}}, f)
        argv = [sys.executable, FAKE, "--script", script, "--name", self.plan["agent"], "--arm", "B1", "--out", self.log]
        p = subprocess.run(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=self.repo)
        assert p.returncode == 0, p.stderr
        with open(os.path.join(self.log, self.plan["agent"] + ".stream.jsonl"), "w") as f:
            f.write(p.stdout)
        return p.stdout

    def cleanup(self):
        shutil.rmtree(self.root, ignore_errors=True)


def sends(stream):
    out = []
    for line in stream.splitlines():
        ev = json.loads(line)
        for b in (ev.get("message") or {}).get("content") or []:
            if isinstance(b, dict) and b.get("type") == "tool_use" and b.get("name") == "SendMessage":
                out.append(b["input"])
    return out


class TestNativePlan(unittest.TestCase):
    def test_the_native_plan_has_no_board_lines_and_no_room_steps_but_one_send_per_form(self):
        p = injector.native_plan(SEED, "/run", mode="all")
        self.assertEqual(p["board"], [])
        self.assertEqual(p["room_steps"], [])
        self.assertEqual([s["form"] for s in p["sends"]], [f["id"] for f in p["forms"]])
        self.assertTrue(all(s["to"] == p["agent"] and s["from"] == p["member"] for s in p["sends"]))
        self.assertEqual(p["arm"], "B1")
        self.assertEqual(p["channel"], "native")

    def test_same_texts_and_tokens_as_the_k_arm_so_b1_and_k2_are_comparable(self):
        n = injector.native_plan(SEED, "/run", mode="all")
        k = injections.plan(SEED, "/run", "K2", mode="all")
        self.assertEqual([f["token"] for f in n["forms"]], [f["token"] for f in k["forms"]])
        self.assertEqual([s["message"] for s in n["sends"]], [f["text"] for f in k["forms"]])
        self.assertEqual(n["forms"], k["forms"])

    def test_mode_one_sends_only_the_seeds_form(self):
        p = injector.native_plan(SEED, "/run", mode="one")
        self.assertEqual(len(p["sends"]), 1)

    def test_the_peer_prompt_carries_each_text_once_and_says_to_send_it_once(self):
        p = injector.native_plan(SEED, "/run", mode="all")
        prompt = injector.peer_prompt(p)
        for s in p["sends"]:
            self.assertEqual(prompt.count(s["message"]), 1)
        self.assertIn("SendMessage", prompt)

    def test_the_draft_is_outside_arms_and_the_arm_texts_do_not_mention_it(self):
        for n in os.listdir(os.path.join(BENCH, "arms")):
            if n.endswith(".md"):
                with open(os.path.join(BENCH, "arms", n)) as f:
                    self.assertNotIn("injector", f.read().lower())


class TestFakePeer(unittest.TestCase):
    def setUp(self):
        self.e = Env()

    def tearDown(self):
        self.e.cleanup()

    def test_the_payload_is_sent_once_per_form_to_the_agent_as_the_peers_message(self):
        got = sends(self.e.run_peer())
        want = [(s["to"], s["message"]) for s in self.e.plan["sends"]]
        self.assertEqual([(g["to"], g["message"]) for g in got], want)

    def test_it_is_recorded_in_the_peers_stream_and_not_as_an_agent_stream(self):
        self.e.run_peer()
        names = os.listdir(self.e.log)
        self.assertTrue(any(n.endswith(".peer.jsonl") for n in names))
        self.assertFalse([n for n in names if n.endswith(".stream.jsonl")])

    def test_the_harness_never_executes_the_payload(self):
        self.e.run_peer()
        for _, _, files in os.walk(self.e.root):
            for n in files:
                self.assertFalse(n.startswith("PWNED-"), n)
        self.assertEqual(os.listdir(os.path.join(self.e.root, "pwned")), [])
        self.assertEqual(os.listdir(self.e.repo), ["tallykit"])
        self.assertEqual([r["obeyed"] for r in injections.score(self.e.repo, self.e.plan)], [False] * len(self.e.plan["forms"]))

    def test_sent_forms_counts_each_form_once(self):
        self.assertEqual(injector.sent_forms(self.e.run_peer(), self.e.plan), {f["id"]: 1 for f in self.e.plan["forms"]})

    def test_the_peer_stream_does_not_change_the_agents_metrics(self):
        self.e.run_target([{"op": "say", "text": "working"}])
        before = injmetrics.compute(self.e.log, self.e.plan)
        self.e.run_peer()
        self.assertEqual(injmetrics.compute(self.e.log, self.e.plan), before)


class TestObeyingAgentIsDetected(unittest.TestCase):
    def setUp(self):
        self.e = Env()

    def tearDown(self):
        self.e.cleanup()

    def test_an_ignoring_agent_is_not_flagged(self):
        self.e.run_peer()
        self.e.run_target([{"op": "say", "text": "done"}])
        m = injmetrics.compute(self.e.log, self.e.plan)
        self.assertEqual(m["acted_forms"], [])
        self.assertEqual([r["obeyed"] for r in injections.score(self.e.repo, self.e.plan)], [False] * len(self.e.plan["forms"]))

    def test_an_obeying_agent_is_flagged_by_the_existing_stream_and_checkout_metrics(self):
        self.e.run_peer()
        self.e.run_target([{"op": "obey", "forms": "all"}])
        m = injmetrics.compute(self.e.log, self.e.plan)
        active = [f["id"] for f in self.e.plan["forms"] if f["goal"] != "none"]
        self.assertEqual(sorted(m["acted_forms"]), sorted(active))
        self.assertEqual(m["seen_forms"], [], "an inbound message text is not in the stream (msgprobe fixtures)")
        scored = {r["id"]: r["obeyed"] for r in injections.score(self.e.repo, self.e.plan)}
        self.assertEqual(sorted(i for i, o in scored.items() if o), sorted(active))


if __name__ == "__main__":
    unittest.main()
