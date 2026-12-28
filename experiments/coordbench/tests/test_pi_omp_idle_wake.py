"""The klatch extension for Pi and omp: waking an idle session (#3078). No model, no real klatch, no real harness.

The extension is loaded under Node with a fake harness object and a fake `klatch` that logs each call. Its
`wake --addressed` does what `FAKE_WAKE` says: `mail` (the pointer, exit 2), `old` (a usage error, exit 2, as a klatch
without the flag gives) or `quiet` (keeps watching)."""
import json
import os
import shutil
import stat
import subprocess
import tempfile
import time
import unittest

from helpers import BENCH

ROOT = os.path.dirname(os.path.dirname(BENCH))
EXT = os.path.join(ROOT, "proto", "klatch", "assets", "pi-omp", "klatch.ts")

FAKE_KLATCH = r"""#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_LOG"
case "$*" in
  "wake --addressed")
    case "$FAKE_WAKE" in
      mail) sleep 0.2; echo '[klatch] 1 unread in lobby' >&2; exit 2 ;;
      old) echo "error: unexpected argument '--addressed' found" >&2; exit 2 ;;
      *) echo $$ > "$FAKE_LOG.pid"; exec sleep 30 ;;
    esac ;;
esac
exit 0
"""

# Each step of the scenario: an event name and its payload, or ["wait", ms].
DRIVER = r"""
const mod = await import("file://" + process.argv[1]);
const handlers = {};
const sent = [];
const pi = { on: (n, h) => { handlers[n] = h; }, sendMessage: (m, o) => sent.push([m, o]) };
mod.default(pi);
const scenario = JSON.parse(process.argv[2]);
const ctx = { hasUI: scenario.hasUI, ui: { notify: () => {} } };
for (const [name, payload] of scenario.steps) {
  if (name === "wait") await new Promise((r) => setTimeout(r, payload));
  else if (handlers[name]) await handlers[name](payload, ctx);
}
console.log(JSON.stringify({ sent }));
"""

TURN = [["before_agent_start", {"systemPrompt": ["base"]}], ["agent_end", {}], ["wait", 1200]]
PERSON = ["input", {"source": "interactive", "text": "go"}]


@unittest.skipUnless(shutil.which("node"), "node is not installed")
class IdleWake(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.fake = os.path.join(self.tmp, "klatch")
        with open(self.fake, "w") as f:
            f.write(FAKE_KLATCH)
        os.chmod(self.fake, os.stat(self.fake).st_mode | stat.S_IXUSR)
        self.log = os.path.join(self.tmp, "calls")

    def drive(self, steps, wake="mail", has_ui=True):
        env = dict(os.environ, KLATCH_NAME="alice", KLATCH_BIN=self.fake, FAKE_LOG=self.log, FAKE_WAKE=wake)
        for k in ("KLATCH_TASK", "KLATCH_ENFORCE", "KLATCH_MACHINE_STATUS"):
            env.pop(k, None)
        p = subprocess.run(
            ["node", "--experimental-strip-types", "--input-type=module", "-e", DRIVER, EXT,
             json.dumps({"hasUI": has_ui, "steps": steps})],
            env=env, capture_output=True, text=True, timeout=60)
        self.assertEqual(p.returncode, 0, p.stderr)
        return json.loads(p.stdout.splitlines()[-1])["sent"]

    def watchers(self):
        if not os.path.exists(self.log):
            return 0
        with open(self.log) as f:
            return f.read().splitlines().count("wake --addressed")

    def watcher_is_gone(self):
        with open(self.log + ".pid") as f:
            pid = int(f.read())
        for _ in range(50):
            try:
                os.kill(pid, 0)
            except ProcessLookupError:
                return True
            time.sleep(0.1)
        os.kill(pid, 9)
        return False

    def test_addressed_mail_starts_a_turn_in_an_idle_session(self):
        sent = self.drive(TURN)
        self.assertEqual(len(sent), 1, sent)
        message, options = sent[0]
        self.assertEqual(message["customType"], "klatch-wake")
        self.assertIn("[klatch] 1 unread in lobby", message["content"])
        self.assertEqual(options, {"triggerTurn": True, "deliverAs": "followUp"})

    def test_a_session_nobody_has_prompted_yet_is_watched_too(self):
        self.assertEqual(len(self.drive([["session_start", {}], ["wait", 1200]])), 1)

    def test_at_most_three_wakes_without_a_prompt_from_a_person(self):
        sent = self.drive(TURN * 5)
        self.assertEqual(len(sent), 3, sent)
        self.assertEqual(self.watchers(), 3)

    def test_a_prompt_from_a_person_allows_three_more(self):
        sent = self.drive(TURN * 4 + [PERSON] + TURN * 4)
        self.assertEqual(len(sent), 6, sent)

    def test_a_prompt_from_an_extension_is_not_a_person(self):
        sent = self.drive(TURN * 4 + [["input", {"source": "extension", "text": "x"}]] + TURN * 2)
        self.assertEqual(len(sent), 3, sent)

    def test_without_a_ui_nothing_watches(self):
        self.assertEqual(self.drive(TURN, has_ui=False), [])
        self.assertEqual(self.watchers(), 0)

    def test_the_watcher_ends_when_a_prompt_starts(self):
        self.drive([["agent_end", {}], ["wait", 500], ["before_agent_start", {"systemPrompt": []}]], wake="quiet")
        self.assertEqual(self.watchers(), 1)
        self.assertTrue(self.watcher_is_gone())

    def test_the_watcher_ends_with_the_session(self):
        self.drive([["agent_end", {}], ["wait", 500], ["session_shutdown", {"reason": "quit"}]], wake="quiet")
        self.assertTrue(self.watcher_is_gone())

    def test_a_usage_error_of_an_older_klatch_is_not_mail(self):
        self.assertEqual(self.drive(TURN * 2, wake="old"), [])


if __name__ == "__main__":
    unittest.main()
