"""Activity events of the Pi and omp extension (#3080): turn start, tool results and turn end, sent to klatch as the
record-only hook runs that #3071's member-time split reads. Off unless opted in; never an argument, output or prompt."""
import json
import os
import subprocess
import time
import unittest

from test_pi_omp_extension import EXT, UnitBase, wait_for
from harness_behaviours import lines
from test_run_fake import NEEDS_BIN, KLATCH_BIN

MARK = "SECRET-MARKER-3080"

DRIVER = """
const [ext, scenario] = [process.argv[1], JSON.parse(process.argv[2])];
const mod = await import("file://" + ext);
const handlers = {};
mod.default({ on: (e, f) => { handlers[e] = f; }, sendMessage: () => {} });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = { handlers: Object.keys(handlers), toolMs: [] };
const fire = async (e, v) => handlers[e] && await handlers[e](v, { cwd: "/work" });
await fire("session_start", { reason: "startup" });
for (const step of scenario.steps) {
  if (step.sleep) await sleep(step.sleep);
  if (step.prompt) await fire("before_agent_start", { prompt: step.prompt, systemPrompt: ["base"] });
  if (step.tool) {
    const t0 = Date.now();
    await fire("tool_result", { toolName: "bash", toolCallId: "c", input: { command: step.tool }, content: [{ type: "text", text: step.tool }] });
    out.toolMs.push(Date.now() - t0);
  }
  if (step.compact) await fire("session_compact", {});
  if (step.end) await fire("agent_end", { messages: [{ content: step.end }] });
}
console.log(JSON.stringify(out));
"""

TURN = [{"prompt": MARK}, {"tool": MARK}, {"end": MARK}]


class Base(UnitBase):
    def run_steps(self, steps, **env):
        e = {"PATH": os.environ["PATH"], "FAKE_KLATCH_LOG": self.log}
        e.update(env)
        r = subprocess.run(["node", "--input-type=module", "-e", DRIVER, EXT, json.dumps({"steps": steps})],
                           env=e, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=90)
        self.assertEqual(r.returncode, 0, r.stderr)
        return json.loads(r.stdout.strip().splitlines()[-1])


class Unit(Base):
    def recorder(self, sleep="0"):
        """A klatch that logs its arguments and standard input."""
        path = os.path.join(self.tmp.name, "recording-klatch")
        with open(path, "w") as f:
            f.write(f'#!/bin/sh\nin=""\n[ "$1" = hook ] && in=$(cat)\nsleep {sleep}\n'
                    'printf "%s | %s\\n" "$*" "$in" >> "$FAKE_KLATCH_LOG"\n')
        os.chmod(path, 0o755)
        return path

    def records(self):
        return [c for c in lines(self.log) if "--record-only" in c]

    def test_off_by_default_no_handler_and_no_event(self):
        for env in ({}, {"KLATCH_MACHINE_STATUS": "0"}):
            out = self.run_steps(TURN, KLATCH_NAME="w1", KLATCH_BIN=self.recorder(), **env)
            self.assertNotIn("tool_result", out["handlers"])
            self.assertNotIn("agent_end", out["handlers"])
            self.assertEqual(self.records(), [])

    def test_opted_in_the_three_events_arrive_in_order_and_carry_nothing_of_the_work(self):
        self.run_steps(TURN, KLATCH_NAME="w1", KLATCH_BIN=self.recorder(), KLATCH_MACHINE_STATUS="1")
        events = [c.split("--event ")[1].split()[0] for c in self.records()]
        self.assertEqual(events, ["UserPromptSubmit", "PostToolUse", "Stop"])
        self.assertNotIn(MARK, "\n".join(lines(self.log)), "an argument, output or prompt left the harness")

    def test_a_compaction_inside_a_turn_does_not_end_it(self):
        self.run_steps([{"prompt": "p"}, {"compact": True}, {"tool": "t"}, {"end": "e"}],
                       KLATCH_NAME="w1", KLATCH_BIN=self.recorder(), KLATCH_MACHINE_STATUS="1")
        events = [c.split("--event ")[1].split()[0] for c in lines(self.log) if "--event " in c]
        self.assertEqual(events, ["UserPromptSubmit", "Stop", "UserPromptSubmit", "PostToolUse", "Stop"])

    def test_a_slow_klatch_adds_no_delay_to_a_tool_call(self):
        out = self.run_steps([{"tool": "a"}, {"tool": "b"}, {"tool": "c"}], KLATCH_NAME="w1",
                             KLATCH_BIN=self.recorder(sleep="1"), KLATCH_MACHINE_STATUS="1")
        self.assertLess(max(out["toolMs"]), 500, out["toolMs"])
        self.assertTrue(wait_for(lambda: len(self.records()) == 3), self.records())


@NEEDS_BIN
class RealKlatch(Base):
    def test_known_sleeps_show_up_as_time_in_and_between_turns(self):
        home, keys = os.path.join(self.tmp.name, "home"), os.path.join(self.tmp.name, "keys")
        os.makedirs(home)
        os.makedirs(keys, mode=0o700)
        env = {"PATH": os.environ["PATH"], "HOME": self.tmp.name, "KLATCH_HOME": home, "KLATCH_KEY_DIR": keys}

        def klatch(*args, name="w1"):
            r = subprocess.run([KLATCH_BIN, *args], env=dict(env, KLATCH_NAME=name), capture_output=True, text=True,
                               stdin=subprocess.DEVNULL, timeout=60)
            self.assertEqual(r.returncode, 0, r.stderr)
            return r.stdout

        klatch("join", "team")
        steps = [{"prompt": "p"}, {"sleep": 2100, "tool": "t"}, {"sleep": 1100, "tool": "t"}, {"end": "e"},
                 {"sleep": 2100, "prompt": "p"}, {"end": "e"}]
        t0 = time.time()
        self.run_steps(steps, KLATCH_NAME="w1", KLATCH_BIN=KLATCH_BIN, KLATCH_ROOM="team", KLATCH_MACHINE_STATUS="1",
                       **{k: env[k] for k in ("HOME", "KLATCH_HOME", "KLATCH_KEY_DIR")})
        wall = time.time() - t0
        got = json.loads(klatch("stats", "--me", "--json"))
        activity = got["time"]
        self.assertEqual(activity["tool_calls"], 2, got)
        self.assertGreaterEqual(activity["in_turn_secs"], 2, got)
        self.assertGreaterEqual(activity["between_turns_secs"], 2, got)
        self.assertLessEqual(activity["in_turn_secs"] + activity["between_turns_secs"], wall + 1, got)


if __name__ == "__main__":
    unittest.main()
