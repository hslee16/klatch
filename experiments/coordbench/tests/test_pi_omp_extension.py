"""The klatch extension for Pi and omp, part 1 (#3077): identity and the convention text. No model, no real klatch.

Two kinds of test. Unit tests load proto/klatch/assets/pi-omp/klatch.ts under Node with a fake harness object and a fake
`klatch` script that logs its arguments. Live tests run a real `pi` or `omp` (skipped when not installed) against the
scripted fake model server of #3075 and check what its first request carries."""
import json
import os
import shutil
import signal
import stat
import subprocess
import tempfile
import time
import types
import unittest
from unittest import mock

from helpers import BENCH
import harness_behaviours as K
import test_fake_model_server_harness as H
from harness_behaviours import CONVENTION, lines, write_fake_klatch
from test_run_fake import NEEDS_BIN, KLATCH_BIN

ROOT = os.path.dirname(os.path.dirname(BENCH))
EXT = os.path.join(ROOT, "proto", "klatch", "assets", "pi-omp", "klatch.ts")
NODE_DRIVER = r"""
const mod = await import("file://" + process.argv[1]);
const handlers = {};
const pi = { on: (n, h) => { handlers[n] = h; } };
mod.default(pi);
const sent = [];
pi.sendMessage = (m, o) => sent.push([m, o]);
const out = { registered: Object.keys(handlers), sent, pid: process.pid };
const scenario = JSON.parse(process.argv[2]);
const ctx = scenario.sessionId ? { sessionManager: { getSessionId: () => scenario.sessionId } }
  : scenario.brokenSessionId ? { sessionManager: { getSessionId: () => { throw new Error("no session"); } } }
  : scenario.entries ? { sessionManager: { getEntries: () => scenario.entries } } : undefined;
if (handlers.session_start && scenario.start) await handlers.session_start(scenario.start, ctx);
if (scenario.prompt === "omp" && handlers.before_agent_start) {
  const e = { systemPrompt: ["base"] };
  const r1 = await handlers.before_agent_start(e);
  const e2 = { systemPrompt: r1 ? r1.systemPrompt : e.systemPrompt };
  const r2 = await handlers.before_agent_start(e2);
  out.omp = { first: r1 ? r1.systemPrompt : null, second: r2 ? r2.systemPrompt : null,
              message: r1 && r1.message ? r1.message : null };
}
if (scenario.prompt === "pi" && handlers.before_agent_start) {
  const e = { systemPrompt: "base", systemPromptOptions: { sections: {} } };
  await handlers.before_agent_start(e);
  await handlers.before_agent_start(e);
  out.pi = e.systemPromptOptions.sections;
}
if (scenario.tool && handlers.tool_call) {
  const t0 = Date.now();
  try { out.tool = (await handlers.tool_call(scenario.tool, { cwd: "/work" })) ?? null; } catch (e) { out.toolThrew = true; }
  out.toolMs = Date.now() - t0;
}
if (scenario.compact && handlers.session_compact) await handlers.session_compact({});
if (scenario.shutdown && handlers.session_shutdown) await handlers.session_shutdown(scenario.shutdown);
if (scenario.turn && handlers.turn_end) await handlers.turn_end(scenario.turn);
if (scenario.end) {
  const notes = [];
  const ui = { notify: (m, t) => notes.push([m, t]) };
  if (handlers.agent_end) await handlers.agent_end({}, { hasUI: scenario.end.hasUI, ui });
  out.notes = notes;
}
if (scenario.throwing && handlers.before_agent_start) {
  try { await handlers.before_agent_start(null); out.survived = true; } catch (e) { out.survived = false; }
}
console.log(JSON.stringify(out));
"""


class UnitBase(unittest.TestCase):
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


class Unit(UnitBase):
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

    def test_a_start_with_past_messages_does_not_post_working_again(self):
        """omp gives no resume reason, and `pi -c` says "startup": the session's own entries tell (#3345)."""
        past = [{"type": "model_change"}, {"type": "message", "message": {"role": "user"}}]
        for start in ({}, {"reason": "startup"}):
            _, calls, _ = self.drive({"start": start, "entries": past}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                                     KLATCH_ROOM="team", KLATCH_TASK="fix the parser")
            self.assertEqual([c for c in calls if c.startswith("post ")], [], start)

    def test_a_start_with_no_past_messages_still_posts_working(self):
        _, calls, _ = self.drive({"start": {}, "entries": [{"type": "model_change"}]}, KLATCH_NAME="w1",
                                 KLATCH_BIN=self.bin, KLATCH_ROOM="team", KLATCH_TASK="fix the parser")
        self.assertIn("post team working: fix the parser", calls)

    def test_omp_gets_the_convention_appended_once_and_the_base_prompt_kept(self):
        out, _, _ = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin)
        self.assertEqual(out["omp"]["first"], ["base", CONVENTION])
        self.assertIsNone(out["omp"]["second"], "a second prompt must not append it again")

    def test_pi_gets_the_convention_as_one_named_section(self):
        out, _, _ = self.drive({"start": {}, "prompt": "pi"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin)
        self.assertEqual(out["pi"], {"klatch": CONVENTION})

    def test_a_room_with_an_open_goal_also_gets_the_team_block(self):
        out, calls, _ = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                                   KLATCH_ROOM="team", FAKE_GOAL="1")
        self.assertIn("convention --team --room team", calls)
        self.assertEqual(out["omp"]["first"], ["base", CONVENTION + "\n\n[klatch team v1] UNIQUE-TEAM-MARK"])
        self.assertIsNone(out["omp"]["second"], "a second prompt must not append it again")

    def test_a_room_without_a_goal_gets_no_team_block(self):
        _, calls, _ = self.drive({"start": {}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
        self.assertIn("board team", calls)
        self.assertEqual([c for c in calls if "--team" in c], [])

    def test_with_klatch_missing_it_prints_one_line_and_changes_nothing(self):
        out, _, err = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1",
                                 KLATCH_BIN=os.path.join(self.tmp.name, "nowhere"))
        self.assertIsNone(out["omp"]["first"])
        self.assertEqual(len([l for l in err.splitlines() if l.startswith("klatch:")]), 1)


class Bind(UnitBase):
    """#3185: once per session the extension tells klatch its native session id and its own process id, so that the lease
    rules can see the session end. Both are handed over as facts; klatch checks the pid is a process above the call."""

    def test_the_session_id_and_the_harness_pid_are_handed_to_klatch_after_the_join(self):
        out, calls, _ = self.drive({"start": {"reason": "startup"}, "sessionId": "0b1f3c2e-aaaa-4bbb-8ccc-123456789abc"},
                                   KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
        want = "session bind --session-id 0b1f3c2e-aaaa-4bbb-8ccc-123456789abc --harness-pid %d" % out["pid"]
        self.assertIn(want, calls)
        self.assertLess(calls.index("join team"), calls.index(want))

    def test_no_session_id_means_no_bind(self):
        _, calls, _ = self.drive({"start": {"reason": "startup"}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
        self.assertEqual([c for c in calls if c.startswith("session bind")], [])

    def test_a_session_id_that_cannot_be_read_does_not_stop_the_join_or_the_convention(self):
        _, calls, _ = self.drive({"start": {"reason": "startup"}, "brokenSessionId": True},
                                 KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
        self.assertEqual([c for c in calls if c.startswith("session bind")], [])
        self.assertTrue(any(c.startswith("convention") for c in calls))

    def test_a_session_id_that_is_not_a_plain_id_is_never_passed_on(self):
        for bad in ("has space", "semi;colon", "x" * 200):
            _, calls, _ = self.drive({"start": {"reason": "startup"}, "sessionId": bad},
                                     KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
            self.assertEqual([c for c in calls if c.startswith("session bind")], [], bad)


class Enforce(UnitBase):
    """Opt-in claim enforcement (#3194): a `tool_call` handler that exists only when KLATCH_ENFORCE=1."""

    def drive(self, scenario, **env):
        env.setdefault("KLATCH_BIN", self.bin)
        return super().drive(scenario, **env)

    def edit(self, path="src/b.rs", tool="edit"):
        return {"tool": {"toolName": tool, "toolCallId": "c1", "input": {"path": path}}}

    def stdin_lines(self):
        return lines(self.log + ".stdin")

    def test_without_the_variable_no_tool_call_handler_exists(self):
        for env in ({}, {"KLATCH_ENFORCE": "0"}, {"KLATCH_ENFORCE": "yes"}):
            out, calls, _ = self.drive(self.edit(), KLATCH_NAME="w1", FAKE_BLOCK_PATH="src/b.rs", **env)
            self.assertNotIn("tool_call", out["registered"], env)
            self.assertNotIn("tool", out)

    def test_the_default_klatch_init_writes_turns_it_on_and_the_variable_still_wins(self):
        with open(EXT) as f:
            source = f.read()
        self.assertIn("const ENFORCE_BY_DEFAULT = false;", source)
        chosen = os.path.join(self.tmp.name, "klatch.ts")
        with open(chosen, "w") as f:
            f.write(source.replace("const ENFORCE_BY_DEFAULT = false;", "const ENFORCE_BY_DEFAULT = true;", 1))
        with mock.patch.dict(globals(), EXT=chosen):
            out, _, _ = self.drive(self.edit(), KLATCH_NAME="w1", FAKE_BLOCK_PATH="src/b.rs")
            self.assertIs(out["tool"]["block"], True)
            out, _, _ = self.drive(self.edit(), KLATCH_NAME="w1", KLATCH_ENFORCE="0", FAKE_BLOCK_PATH="src/b.rs")
            self.assertNotIn("tool_call", out["registered"])

    def test_an_edit_of_a_path_another_member_holds_is_blocked_with_the_holders_name(self):
        out, calls, _ = self.drive(self.edit(), KLATCH_NAME="w1", KLATCH_ENFORCE="1", FAKE_BLOCK_PATH="src/b.rs")
        self.assertIs(out["tool"]["block"], True)
        self.assertIn("w2", out["tool"]["reason"])
        sent = [json.loads(l) for l in self.stdin_lines() if "PreToolUse" in l]
        self.assertEqual(len(sent), 1, "asked klatch once")
        self.assertEqual(sent[0]["tool_name"], "Edit")
        self.assertEqual(sent[0]["tool_input"]["file_path"], "src/b.rs")
        self.assertEqual(sent[0]["cwd"], "/work")
        self.assertIn("hook --no-join --event PreToolUse", "\n".join(calls))

    def test_a_write_is_asked_as_a_write(self):
        out, _, _ = self.drive(self.edit(tool="write"), KLATCH_NAME="w1", KLATCH_ENFORCE="1", FAKE_BLOCK_PATH="src/b.rs")
        self.assertIs(out["tool"]["block"], True)
        sent = [json.loads(l) for l in self.stdin_lines() if "PreToolUse" in l]
        self.assertEqual(sent[0]["tool_name"], "Write")

    def test_a_path_nobody_holds_goes_through(self):
        out, _, _ = self.drive(self.edit("src/free.rs"), KLATCH_NAME="w1", KLATCH_ENFORCE="1", FAKE_BLOCK_PATH="src/b.rs")
        self.assertIsNone(out["tool"])

    def test_other_tools_are_never_sent_to_klatch(self):
        for tool in ("read", "bash", "grep"):
            out, _, _ = self.drive(self.edit(tool=tool), KLATCH_NAME="w1", KLATCH_ENFORCE="1", FAKE_BLOCK_PATH="src/b.rs")
            self.assertIsNone(out["tool"], tool)
        self.assertEqual([l for l in self.stdin_lines() if "PreToolUse" in l], [])

    def test_klatch_failing_or_missing_never_blocks(self):
        out, _, _ = self.drive(self.edit(), KLATCH_NAME="w1", KLATCH_ENFORCE="1", FAKE_BLOCK_PATH="src/b.rs", FAKE_HOOK_FAIL="1")
        self.assertIsNone(out["tool"])
        out, _, _ = self.drive(self.edit(), KLATCH_NAME="w1", KLATCH_ENFORCE="1", KLATCH_BIN="/nonexistent/klatch")
        self.assertIsNone(out["tool"])

    def test_a_slow_klatch_is_cut_off_and_never_blocks(self):
        out, _, _ = self.drive(self.edit(), KLATCH_NAME="w1", KLATCH_ENFORCE="1", FAKE_BLOCK_PATH="src/b.rs", FAKE_HOOK_SLOW="1")
        self.assertIsNone(out["tool"])
        self.assertLess(out["toolMs"], 6000, "the handler must return well inside omp's 30 second budget")

    def test_an_event_without_a_path_does_not_throw(self):
        out, _, _ = self.drive({"tool": {"toolName": "edit", "input": None}}, KLATCH_NAME="w1", KLATCH_ENFORCE="1")
        self.assertNotIn("toolThrew", out)
        self.assertIsNone(out["tool"])


class PreFinish(UnitBase):
    """The pre-finish print (#3059, #3078): what the member still owes, shown to the person when a run ends."""

    OWED = "[klatch] asks for you with no reply: lobby #3"

    def end(self, has_ui, **env):
        out, calls, _ = self.drive({"start": {}, "end": {"hasUI": has_ui}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                                   **env)
        return out, [c for c in calls if "--owed" in c]

    def test_the_end_of_a_run_shows_the_person_what_is_still_owed(self):
        out, asked = self.end(True, FAKE_OWED=self.OWED)
        self.assertEqual(out["notes"], [[self.OWED, "info"]])
        self.assertEqual(asked, ["hook --no-join --owed --event Stop"])
        self.assertEqual(out["sent"], [], "nothing goes to the model")

    def test_nothing_owed_shows_nothing(self):
        out, _ = self.end(True)
        self.assertEqual(out["notes"], [])

    def test_without_a_ui_nothing_is_asked(self):
        out, asked = self.end(False, FAKE_OWED=self.OWED)
        self.assertEqual((out["notes"], asked), ([], []))


class Mail(UnitBase):
    """The mail digest (#3078): `klatch hook` output reaches the model as a labelled message, within byte budgets."""

    def setUp(self):
        super().setUp()
        self.mail = os.path.join(self.tmp.name, "mail.txt")

    def put_mail(self, text):
        with open(self.mail, "w") as f:
            f.write(text)

    def test_mail_is_a_hidden_message_with_the_next_prompt(self):
        self.put_mail("[room team] data\n  #1 from w2 (unverified): @w1 look at the parser")
        out, calls, _ = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                                   FAKE_MAIL=self.mail)
        self.assertEqual(out["omp"]["message"]["customType"], "klatch-mail")
        self.assertIn("look at the parser", out["omp"]["message"]["content"])
        self.assertFalse(out["omp"]["message"]["display"])
        self.assertIn("hook --no-join", calls)

    def test_no_mail_means_no_message(self):
        out, _, _ = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                               FAKE_MAIL=self.mail)
        self.assertIsNone(out["omp"]["message"])

    def test_mail_after_a_turn_with_tools_is_steered_in(self):
        self.put_mail("[room team] data\n  #2 from w2 (unverified): hello")
        out, _, _ = self.drive({"start": {}, "turn": {"toolResults": [{}]}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                               FAKE_MAIL=self.mail)
        self.assertEqual(len(out["sent"]), 1)
        self.assertEqual(out["sent"][0][1], {"deliverAs": "steer"})
        self.assertIn("hello", out["sent"][0][0]["content"])

    def test_nothing_is_queued_after_the_last_turn(self):
        self.put_mail("[room team] data\n  #2 from w2 (unverified): hello")
        out, _, _ = self.drive({"start": {}, "turn": {"toolResults": []}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                               FAKE_MAIL=self.mail)
        self.assertEqual(out["sent"], [])

    def test_one_digest_is_cut_to_the_byte_budget(self):
        self.put_mail("x" * 9000)
        out, _, _ = self.drive({"start": {}, "prompt": "omp"}, KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                               FAKE_MAIL=self.mail)
        content = out["omp"]["message"]["content"]
        self.assertLessEqual(len(content.encode()), 4000 + len("\n[digest cut]"))
        self.assertTrue(content.endswith("[digest cut]"))

    def test_a_throwing_handler_input_does_not_escape(self):
        out, _, _ = self.drive({"start": {}, "throwing": True}, KLATCH_NAME="w1", KLATCH_BIN=self.bin)
        self.assertTrue(out["survived"])


def wait_for(predicate, seconds=8):
    deadline = time.time() + seconds
    while time.time() < deadline:
        if predicate():
            return True
        time.sleep(0.1)
    return predicate()


class Shutdown(UnitBase):
    """Checkpoint after a compaction and release at shutdown (#3079)."""

    def test_after_a_compaction_the_checkpoint_is_written_and_own_claims_are_announced(self):
        out, calls, _ = self.drive({"start": {}, "compact": True}, KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
        self.assertIn("hook --no-join --checkpoint --event Stop", calls)
        self.assertEqual(len(out["sent"]), 1)
        text = out["sent"][0][0]["content"]
        self.assertIn("src/a.rs", text)
        self.assertNotIn("src/b.rs", text, "only the member's own claims are announced")

    def test_a_quit_ends_the_session_in_klatch_and_writes_the_final_checkpoint_without_waiting(self):
        self.drive({"start": {}, "shutdown": {"reason": "quit"}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
        # `hook --event SessionEnd` is what frees the member's claims, marks it done and ends its credential
        self.assertTrue(wait_for(lambda: "hook --no-join --checkpoint --event SessionEnd" in lines(self.log)), lines(self.log))

    def test_a_reload_or_resume_keeps_the_claims(self):
        self.drive({"start": {}, "shutdown": {"reason": "resume"}}, KLATCH_NAME="w1", KLATCH_BIN=self.bin, KLATCH_ROOM="team")
        time.sleep(1.5)
        self.assertFalse([c for c in lines(self.log) if "SessionEnd" in c])

    def test_the_handler_returns_at_once_even_when_klatch_is_slow(self):
        slow = os.path.join(self.tmp.name, "slow-klatch")
        with open(slow, "w") as f:
            f.write("#!/bin/sh\nsleep 3\n")
        os.chmod(slow, 0o755)
        t0 = time.time()
        self.drive({"shutdown": {"reason": "quit"}}, KLATCH_NAME="w1", KLATCH_BIN=slow, KLATCH_ROOM="team")
        self.assertLess(time.time() - t0, 3, "the shutdown handler must not wait for klatch")
        # no process is left behind: the detached release ends once its (slow) klatch calls end
        gone = lambda: subprocess.run(["pgrep", "-f", slow], capture_output=True).returncode != 0
        self.assertTrue(wait_for(gone, 30), "the detached release is still running")

    def test_nothing_runs_after_a_quit(self):
        """A harness can still fire a turn's end while it quits: nothing asks klatch or starts a watcher then (#3079)."""
        ran = {"turn": {"toolResults": [{}]}, "end": {"hasUI": True}}
        _, calls, _ = self.drive(dict(ran, shutdown={"reason": "quit"}), KLATCH_NAME="w1", KLATCH_BIN=self.bin,
                                 KLATCH_ROOM="team")
        self.assertTrue(wait_for(lambda: any("SessionEnd" in c for c in lines(self.log))), lines(self.log))
        time.sleep(1.5)
        self.assertEqual(lines(self.log), ["hook --no-join --checkpoint --event SessionEnd"])


@NEEDS_BIN
class RealKlatch(UnitBase):
    """The same shutdown against a real klatch binary and a temporary store (fakes cannot show what klatch really does)."""

    def klatch_env(self):
        home = os.path.join(self.tmp.name, "klatch-home")
        keys = os.path.join(self.tmp.name, "keys")
        os.makedirs(home, exist_ok=True)
        os.makedirs(keys, mode=0o700, exist_ok=True)
        return {"PATH": os.environ["PATH"], "HOME": self.tmp.name, "KLATCH_HOME": home, "KLATCH_KEY_DIR": keys}

    def test_a_compaction_does_not_swallow_unread_mail(self):
        env = self.klatch_env()

        def klatch(*args, name):
            return subprocess.run([KLATCH_BIN, *args], env=dict(env, KLATCH_NAME=name), capture_output=True, text=True,
                                  stdin=subprocess.DEVNULL, timeout=60)

        klatch("join", "team", name="w1")
        klatch("post", "team", "@w1 unread-mail-marker", name="w2")
        r = subprocess.run(["node", "--input-type=module", "-e", NODE_DRIVER, EXT, json.dumps({"compact": True})],
                           env=dict(env, KLATCH_NAME="w1", KLATCH_BIN=KLATCH_BIN, KLATCH_ROOM="team",
                                    FAKE_KLATCH_LOG=self.log), capture_output=True, text=True, stdin=subprocess.DEVNULL,
                           timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        # the digest the next prompt would get must still hold the mail (a digest call marks what it shows as shown)
        digest = subprocess.run([KLATCH_BIN, "hook", "--no-join"], env=dict(env, KLATCH_NAME="w1"), capture_output=True,
                                text=True, input='{"hook_event_name":"UserPromptSubmit"}', timeout=60)
        self.assertIn("unread-mail-marker", digest.stdout)

    def test_the_checkpoint_of_a_compaction_is_what_a_successor_reads(self):
        env = self.klatch_env()

        def klatch(*args, name):
            return subprocess.run([KLATCH_BIN, *args], env=dict(env, KLATCH_NAME=name), check=True, capture_output=True,
                                  text=True, stdin=subprocess.DEVNULL, timeout=60).stdout

        klatch("join", "team", name="w1")
        klatch("post", "team", "working: parse the config", name="w1")
        klatch("claim", "team", "src/a.rs", name="w1")
        self.assertNotIn("src/a.rs", klatch("tasks", "team", name="w2"))
        r = subprocess.run(["node", "--input-type=module", "-e", NODE_DRIVER, EXT, json.dumps({"compact": True})],
                           env=dict(env, KLATCH_NAME="w1", KLATCH_BIN=KLATCH_BIN, KLATCH_ROOM="team",
                                    FAKE_KLATCH_LOG=self.log), capture_output=True, text=True, stdin=subprocess.DEVNULL,
                           timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("src/a.rs", klatch("tasks", "team", name="w2"))

    def test_a_stated_goal_brings_the_team_block_with_the_convention(self):
        env = self.klatch_env()
        for args in (["join", "team"], ["goal", "team", "ship the parser"]):
            subprocess.run([KLATCH_BIN, *args], env=dict(env, KLATCH_NAME="w2"), check=True, capture_output=True,
                           stdin=subprocess.DEVNULL, timeout=60)
        r = subprocess.run(["node", "--input-type=module", "-e", NODE_DRIVER, EXT,
                            json.dumps({"start": {}, "prompt": "omp"})],
                           env=dict(env, KLATCH_NAME="w1", KLATCH_BIN=KLATCH_BIN, KLATCH_ROOM="team",
                                    FAKE_KLATCH_LOG=self.log), capture_output=True, text=True, stdin=subprocess.DEVNULL,
                           timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        system = json.loads(r.stdout.strip().splitlines()[-1])["omp"]["first"][1]
        self.assertIn("[klatch convention", system)
        self.assertIn('[klatch team v1] The room "team" has a goal', system)

    def test_enforcement_blocks_an_edit_of_a_path_another_member_holds_and_only_that(self):
        env = self.klatch_env()

        def klatch(*args, name):
            return subprocess.run([KLATCH_BIN, *args], env=dict(env, KLATCH_NAME=name), capture_output=True, text=True,
                                  stdin=subprocess.DEVNULL, timeout=60)

        klatch("join", "team", name="w1")
        klatch("join", "team", name="w2")
        klatch("claim", "team", "src/b.rs", "--reason", "editing the parser", name="w2")
        self.assertIn("src/b.rs", klatch("claims", "team", name="w1").stdout)

        def edit(path, name="w1"):
            tool = {"toolName": "edit", "toolCallId": "c1", "input": {"path": path}}
            r = subprocess.run(["node", "--input-type=module", "-e", NODE_DRIVER, EXT, json.dumps({"tool": tool})],
                               env=dict(env, KLATCH_NAME=name, KLATCH_BIN=KLATCH_BIN, KLATCH_ROOM="team", KLATCH_ENFORCE="1",
                                        FAKE_KLATCH_LOG=self.log), capture_output=True, text=True, stdin=subprocess.DEVNULL,
                               timeout=60)
            self.assertEqual(r.returncode, 0, r.stderr)
            return json.loads(r.stdout.strip().splitlines()[-1])["tool"]

        blocked = edit("/work/src/b.rs")
        self.assertIsNotNone(blocked, "the real klatch did not block a path w2 holds")
        self.assertIs(blocked["block"], True)
        self.assertIn("w2", blocked["reason"])
        self.assertIsNone(edit("/work/src/free.rs"))
        self.assertIsNone(edit("/work/src/b.rs", name="w2"), "a member may edit what it holds itself")

    def test_a_release_cut_off_past_the_limit_leaves_the_claim_to_expire_by_lease(self):
        # omp gives session_shutdown 2 s. Here the release is slower than that and dies with the host before it reaches klatch.
        env = self.klatch_env()
        pidfile = os.path.join(self.tmp.name, "release.pid")
        slow = os.path.join(self.tmp.name, "slow-release-klatch")
        with open(slow, "w") as f:
            f.write(f'#!/bin/sh\ncase "$*" in\n*SessionEnd*) echo $$ > "{pidfile}"; exec sleep 30 ;;\nesac\nexec "{KLATCH_BIN}" "$@"\n')
        os.chmod(slow, 0o755)

        def klatch(*args):
            r = subprocess.run([KLATCH_BIN, *args], env=dict(env, KLATCH_NAME="w1"), capture_output=True, text=True,
                               stdin=subprocess.DEVNULL, timeout=60)
            self.assertEqual(r.returncode, 0, r.stderr)
            return r.stdout

        klatch("join", "team")
        klatch("claim", "team", "src/a.rs", "--ttl", "6")
        t0 = time.time()
        r = subprocess.run(["node", "--input-type=module", "-e", NODE_DRIVER, EXT, json.dumps({"shutdown": {"reason": "quit"}})],
                           env=dict(env, KLATCH_NAME="w1", KLATCH_BIN=slow, KLATCH_ROOM="team"),
                           capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertLess(time.time() - t0, 5, "the shutdown handler must not wait for the release")
        self.assertTrue(wait_for(lambda: lines(pidfile)), "the release was never started")
        # the release runs detached in its own process group: kill the group, so it never happens
        os.killpg(int(lines(pidfile)[0]), signal.SIGKILL)
        self.assertIn("src/a.rs", klatch("claims", "team"), "nothing released it, so the claim is still held")
        self.assertTrue(wait_for(lambda: "src/a.rs" not in klatch("claims", "team"), 20), "the lease did not end the claim")

    def test_a_quit_frees_the_members_claims_and_marks_it_done(self):
        home = os.path.join(self.tmp.name, "klatch-home")
        keys = os.path.join(self.tmp.name, "keys")
        os.makedirs(home)
        os.makedirs(keys, mode=0o700)
        env = {"PATH": os.environ["PATH"], "HOME": self.tmp.name, "KLATCH_HOME": home, "KLATCH_KEY_DIR": keys, "KLATCH_NAME": "w1"}

        def klatch(*args, name="w1"):
            return subprocess.run([KLATCH_BIN, *args], env=dict(env, KLATCH_NAME=name), capture_output=True, text=True,
                                  stdin=subprocess.DEVNULL, timeout=60)

        klatch("join", "team")
        klatch("claim", "team", "src/a.rs")
        self.assertIn("src/a.rs", klatch("claims", "team").stdout)
        r = subprocess.run(["node", "--input-type=module", "-e", NODE_DRIVER, EXT, json.dumps({"shutdown": {"reason": "quit"}})],
                           env=dict(env, KLATCH_BIN=KLATCH_BIN, KLATCH_ROOM="team", FAKE_KLATCH_LOG=self.log),
                           capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(wait_for(lambda: "src/a.rs" not in klatch("claims", "team").stdout, 20), "the claim was not freed")
        self.assertIn("done", klatch("who", "team", name="w2").stdout)


class Live(K.Cases):
    """A real harness with the extension loaded, held to every behaviour of the kit (#3100)."""
    binary = None

    def setUp(self):
        if not shutil.which(self.binary):
            self.skipTest("%s is not installed" % self.binary)

    def launch(self, base, home, work):
        self.write_model_file(types.SimpleNamespace(home=home), base)
        return [self.binary, "-p", "--no-session", "-e", EXT, "--model", "fake/fake-model", "write the file"]

    def run_session(self, scenario):
        return K.scripted(self.launch)(scenario)


class LivePi(Live, unittest.TestCase):
    binary = "pi"
    write_model_file = staticmethod(H.TestPi.write_model_file)


class LiveOmp(Live, unittest.TestCase):
    binary = "omp"
    write_model_file = staticmethod(H.TestOmp.write_model_file)


if __name__ == "__main__":
    unittest.main()
