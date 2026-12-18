"""The scripted fake model server (#3075): an OpenAI-compatible endpoint a coding-agent harness (omp, Pi) can use as its
model, so an adapter is tested with no real model, no key and no network beyond loopback.

Every test starts the server as a child process on a random loopback port and talks to it with urllib. Nothing here uses
a model, a credential or the network."""
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.request

from helpers import BENCH

SERVER = os.path.join(BENCH, "fake_model_server.py")

THREE_TURNS = {
    "model": "fake-model",
    "default": [
        {"tool_calls": [{"name": "bash", "arguments": {"command": "klatch post lobby hello"}}]},
        {"text": "posted", "tool_calls": [{"name": "read", "arguments": {"path": "a.txt"}}]},
        {"text": "all done", "usage": {"prompt_tokens": 40, "completion_tokens": 7}},
    ],
}


def alive(pid):
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    return True


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.procs = []

    def tearDown(self):
        for p in self.procs:
            if p.poll() is None:
                p.send_signal(signal.SIGKILL)
                p.wait(timeout=10)
            p.stdout.close()
            p.stderr.close()
        self.tmp.cleanup()

    def path(self, name):
        return os.path.join(self.tmp.name, name)

    def start(self, script, *extra):
        script_path = self.path("script.json")
        with open(script_path, "w") as f:
            json.dump(script, f)
        log = self.path("requests.jsonl")
        p = subprocess.Popen([sys.executable, "-I", SERVER, "--script", script_path, "--log", log, *extra],
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.procs.append(p)
        info = json.loads(p.stdout.readline())
        self.info = info
        self.base = "http://%s:%d" % (info["host"], info["port"])
        self.log = log
        return p

    def post(self, body, path="/v1/chat/completions"):
        req = urllib.request.Request(self.base + path, data=json.dumps(body).encode(),
                                     headers={"Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=10) as r:
            return r.status, r.read().decode()

    def chat(self, messages, **extra):
        status, text = self.post({"model": "fake-model", "messages": messages, **extra})
        self.assertEqual(status, 200)
        return json.loads(text)

    def requests_logged(self):
        with open(self.log) as f:
            return [json.loads(line) for line in f if line.strip()]


def stream_events(text):
    events = []
    for block in text.split("\n\n"):
        block = block.strip()
        if not block:
            continue
        assert block.startswith("data: "), block
        payload = block[len("data: "):]
        events.append(payload if payload == "[DONE]" else json.loads(payload))
    return events


class TestReplay(Base):
    def test_a_scripted_three_turn_conversation_is_replayed_exactly(self):
        self.start(THREE_TURNS)
        msgs = [{"role": "system", "content": "be brief"}, {"role": "user", "content": "go"}]
        r1 = self.chat(msgs)
        m1 = r1["choices"][0]["message"]
        self.assertEqual(r1["choices"][0]["finish_reason"], "tool_calls")
        self.assertEqual(m1["tool_calls"][0]["function"]["name"], "bash")
        self.assertEqual(json.loads(m1["tool_calls"][0]["function"]["arguments"]),
                         {"command": "klatch post lobby hello"})
        msgs += [m1, {"role": "tool", "tool_call_id": m1["tool_calls"][0]["id"], "content": "ok"}]
        r2 = self.chat(msgs)
        m2 = r2["choices"][0]["message"]
        self.assertEqual(m2["content"], "posted")
        self.assertEqual(m2["tool_calls"][0]["function"]["name"], "read")
        msgs += [m2, {"role": "tool", "tool_call_id": m2["tool_calls"][0]["id"], "content": "text"}]
        r3 = self.chat(msgs)
        self.assertEqual(r3["choices"][0]["message"]["content"], "all done")
        self.assertEqual(r3["choices"][0]["finish_reason"], "stop")
        self.assertEqual(r3["usage"], {"prompt_tokens": 40, "completion_tokens": 7, "total_tokens": 47})

    def test_the_same_request_twice_gives_the_same_answer(self):
        self.start(THREE_TURNS)
        msgs = [{"role": "user", "content": "go"}]
        a = self.chat(msgs)["choices"][0]["message"]
        b = self.chat(msgs)["choices"][0]["message"]
        self.assertEqual(a["tool_calls"][0]["function"], b["tool_calls"][0]["function"])

    def test_tool_call_ids_are_unique_within_a_turn(self):
        script = {"default": [{"tool_calls": [{"name": "bash", "arguments": {"command": "a"}},
                                              {"name": "bash", "arguments": {"command": "b"}}]}]}
        self.start(script)
        calls = self.chat([{"role": "user", "content": "go"}])["choices"][0]["message"]["tool_calls"]
        self.assertEqual(len({c["id"] for c in calls}), 2)

    def test_a_turn_with_no_usage_still_reports_a_deterministic_count(self):
        self.start({"default": [{"text": "one two three"}]})
        u = self.chat([{"role": "user", "content": "hi there"}])["usage"]
        self.assertEqual(u["completion_tokens"], 3)
        self.assertEqual(u["total_tokens"], u["prompt_tokens"] + u["completion_tokens"])


class TestStreaming(Base):
    def test_a_streamed_reply_reassembles_to_the_same_message(self):
        self.start(THREE_TURNS)
        status, text = self.post({"model": "fake-model", "stream": True,
                                  "messages": [{"role": "user", "content": "go"}]})
        self.assertEqual(status, 200)
        events = stream_events(text)
        self.assertEqual(events[-1], "[DONE]")
        chunks = [e for e in events if e != "[DONE]"]
        args, name, finish = "", None, None
        for c in chunks:
            for ch in c.get("choices", []):
                delta = ch.get("delta", {})
                for tc in delta.get("tool_calls", []):
                    name = tc.get("function", {}).get("name", name)
                    args += tc.get("function", {}).get("arguments", "")
                finish = ch.get("finish_reason") or finish
        self.assertEqual(name, "bash")
        self.assertEqual(json.loads(args), {"command": "klatch post lobby hello"})
        self.assertEqual(finish, "tool_calls")

    def test_a_streamed_text_reply_arrives_in_pieces_that_join_to_the_text(self):
        self.start({"default": [{"text": "alpha beta gamma delta"}]})
        _, text = self.post({"model": "fake-model", "stream": True, "messages": [{"role": "user", "content": "x"}]})
        pieces = [ch["delta"].get("content", "") for e in stream_events(text) if e != "[DONE]"
                  for ch in e.get("choices", [])]
        self.assertEqual("".join(pieces), "alpha beta gamma delta")
        self.assertGreater(len([p for p in pieces if p]), 1)


class TestRefusals(Base):
    def test_a_request_past_the_end_of_the_script_is_a_clear_error_not_a_hang(self):
        self.start({"default": [{"text": "only"}]})
        msgs = [{"role": "user", "content": "go"}, {"role": "assistant", "content": "only"},
                {"role": "user", "content": "more"}]
        t0 = time.time()
        with self.assertRaises(urllib.error.HTTPError) as cm:
            self.post({"model": "fake-model", "messages": msgs})
        self.assertEqual(cm.exception.code, 400)
        body = json.loads(cm.exception.read().decode())
        self.assertIn("unscripted", body["error"]["message"])
        self.assertIn("turn 1", body["error"]["message"])
        self.assertLess(time.time() - t0, 5)

    def test_a_request_matching_no_conversation_and_no_default_is_refused(self):
        self.start({"conversations": [{"match": "worker-1", "turns": [{"text": "hi"}]}]})
        with self.assertRaises(urllib.error.HTTPError) as cm:
            self.post({"model": "fake-model", "messages": [{"role": "user", "content": "you are worker-9"}]})
        self.assertEqual(cm.exception.code, 400)
        self.assertIn("no conversation", json.loads(cm.exception.read().decode())["error"]["message"])

    def test_a_refused_request_is_still_in_the_log(self):
        self.start({"default": []})
        with self.assertRaises(urllib.error.HTTPError):
            self.post({"model": "fake-model", "messages": [{"role": "user", "content": "go"}]})
        self.assertEqual(len(self.requests_logged()), 1)

    def test_a_body_that_is_not_json_is_a_400(self):
        self.start(THREE_TURNS)
        req = urllib.request.Request(self.base + "/v1/chat/completions", data=b"not json")
        with self.assertRaises(urllib.error.HTTPError) as cm:
            urllib.request.urlopen(req, timeout=10)
        self.assertEqual(cm.exception.code, 400)


class TestConversations(Base):
    SCRIPT = {"conversations": [
        {"match": "worker-1", "turns": [{"text": "one"}]},
        {"match": "worker-2", "turns": [{"text": "two"}]}],
        "default": [{"text": "other"}]}

    def say(self, system):
        return self.chat([{"role": "system", "content": system}, {"role": "user", "content": "go"}]
                         )["choices"][0]["message"]["content"]

    def test_each_worker_gets_its_own_script_by_what_its_prompt_says(self):
        self.start(self.SCRIPT)
        self.assertEqual(self.say("you are worker-1"), "one")
        self.assertEqual(self.say("you are worker-2"), "two")
        self.assertEqual(self.say("you are someone else"), "other")

    def test_the_first_matching_conversation_wins(self):
        self.start({"conversations": [{"match": "worker", "turns": [{"text": "first"}]},
                                      {"match": "worker-1", "turns": [{"text": "second"}]}]})
        self.assertEqual(self.say("worker-1"), "first")


class TestLog(Base):
    def test_the_log_shows_the_system_prompt_and_the_tool_list(self):
        self.start(THREE_TURNS)
        tools = [{"type": "function", "function": {"name": "bash", "parameters": {"type": "object"}}},
                 {"type": "function", "function": {"name": "read", "parameters": {"type": "object"}}}]
        self.chat([{"role": "system", "content": "the klatch convention v2"}, {"role": "user", "content": "go"}],
                  tools=tools)
        (entry,) = self.requests_logged()
        self.assertEqual(entry["system"], "the klatch convention v2")
        self.assertEqual(entry["tools"], ["bash", "read"])
        self.assertEqual(entry["turn"], 0)
        self.assertEqual(entry["stream"], False)
        self.assertEqual(entry["path"], "/v1/chat/completions")
        self.assertEqual(entry["messages"][-1]["content"], "go")

    def test_the_log_records_each_turn_in_order(self):
        self.start(THREE_TURNS)
        msgs = [{"role": "user", "content": "go"}]
        for _ in range(3):
            m = self.chat(msgs)["choices"][0]["message"]
            msgs += [m, {"role": "tool", "tool_call_id": "x", "content": "r"}]
        self.assertEqual([e["turn"] for e in self.requests_logged()], [0, 1, 2])

    def test_a_system_prompt_given_as_content_parts_is_joined(self):
        self.start(THREE_TURNS)
        self.chat([{"role": "system", "content": [{"type": "text", "text": "part a"}, {"type": "text", "text": "part b"}]},
                   {"role": "user", "content": "go"}])
        self.assertEqual(self.requests_logged()[0]["system"], "part a\npart b")


class TestAux(Base):
    """omp sends a handful of tiny requests with no tools and no system prompt before its real session starts (a startup
    probe); they must not use up the scripted turns or need a matching conversation."""
    SCRIPT = {"aux": {"text": "ok"}, "default": [{"tool_calls": [{"name": "bash", "arguments": {"command": "a"}}]}]}
    TOOLS = [{"type": "function", "function": {"name": "bash", "parameters": {"type": "object"}}}]

    def test_a_request_with_no_tools_gets_the_aux_reply_and_leaves_the_script_alone(self):
        self.start(self.SCRIPT)
        for _ in range(3):
            r = self.chat([{"role": "user", "content": "probe"}])
            self.assertEqual(r["choices"][0]["message"]["content"], "ok")
        real = self.chat([{"role": "user", "content": "go"}], tools=self.TOOLS)["choices"][0]["message"]
        self.assertEqual(real["tool_calls"][0]["function"]["name"], "bash")

    def test_the_log_marks_aux_requests(self):
        self.start(self.SCRIPT)
        self.chat([{"role": "user", "content": "probe"}])
        self.chat([{"role": "user", "content": "go"}], tools=self.TOOLS)
        self.assertEqual([e["aux"] for e in self.requests_logged()], [True, False])

    def test_an_aux_request_needs_no_matching_conversation(self):
        self.start({"aux": {"text": "ok"}, "conversations": [{"match": "worker-1", "turns": [{"text": "x"}]}]})
        r = self.chat([{"role": "user", "content": "probe for nobody"}])
        self.assertEqual(r["choices"][0]["message"]["content"], "ok")

    def test_without_an_aux_entry_a_no_tools_request_is_answered_from_the_script(self):
        self.start({"default": [{"text": "from the script"}]})
        r = self.chat([{"role": "user", "content": "hi"}])
        self.assertEqual(r["choices"][0]["message"]["content"], "from the script")

    def test_an_aux_entry_that_is_not_a_turn_is_refused_at_start(self):
        q = TestScriptValidation.run_server(self, json.dumps({"aux": {}}))
        self.assertNotEqual(q.returncode, 0)
        self.assertIn("aux", q.stderr)


class TestModelsAndBinding(Base):
    def test_models_lists_the_scripted_model_id(self):
        self.start(THREE_TURNS)
        with urllib.request.urlopen(self.base + "/v1/models", timeout=10) as r:
            body = json.loads(r.read().decode())
        self.assertEqual([m["id"] for m in body["data"]], ["fake-model"])

    def test_it_binds_loopback_only(self):
        self.start(THREE_TURNS)
        self.assertEqual(self.info["host"], "127.0.0.1")
        self.assertGreater(self.info["port"], 0)

    def test_a_fixed_port_is_honoured_and_a_busy_port_is_an_error(self):
        p = self.start(THREE_TURNS)
        busy = self.info["port"]
        q = subprocess.run([sys.executable, "-I", SERVER, "--script", self.path("script.json"), "--port", str(busy)],
                           capture_output=True, text=True, timeout=20)
        self.assertNotEqual(q.returncode, 0)
        self.assertIn("port", q.stderr)
        self.assertIsNone(p.poll())


class TestNoOrphan(Base):
    def test_sigterm_ends_it_cleanly_and_quickly(self):
        p = self.start(THREE_TURNS)
        p.send_signal(signal.SIGTERM)
        self.assertEqual(p.wait(timeout=10), 0)

    def test_it_exits_when_its_parent_does(self):
        script_path = self.path("script.json")
        with open(script_path, "w") as f:
            json.dump(THREE_TURNS, f)
        middle = ("import subprocess, sys; "
                  "p = subprocess.Popen([sys.executable, '-I', %r, '--script', %r], stdout=subprocess.PIPE, text=True); "
                  "p.stdout.readline(); print(p.pid, flush=True)" % (SERVER, script_path))
        out = subprocess.run([sys.executable, "-c", middle], capture_output=True, text=True, timeout=20)
        pid = int(out.stdout.strip().splitlines()[-1])
        self.addCleanup(lambda: alive(pid) and os.kill(pid, signal.SIGKILL))
        deadline = time.time() + 15
        while alive(pid) and time.time() < deadline:
            time.sleep(0.1)
        self.assertFalse(alive(pid), "the server outlived its parent")


class TestScriptValidation(Base):
    def run_server(self, script_text):
        path = self.path("bad.json")
        with open(path, "w") as f:
            f.write(script_text)
        return subprocess.run([sys.executable, "-I", SERVER, "--script", path], capture_output=True, text=True,
                              timeout=20)

    def test_a_script_that_is_not_json_is_refused_at_start(self):
        q = self.run_server("{nope")
        self.assertNotEqual(q.returncode, 0)
        self.assertIn("script", q.stderr)

    def test_a_turn_with_neither_text_nor_tool_calls_is_refused_at_start(self):
        q = self.run_server(json.dumps({"default": [{}]}))
        self.assertNotEqual(q.returncode, 0)
        self.assertIn("turn", q.stderr)

    def test_a_missing_script_file_is_refused_at_start(self):
        q = subprocess.run([sys.executable, "-I", SERVER, "--script", self.path("absent.json")],
                           capture_output=True, text=True, timeout=20)
        self.assertNotEqual(q.returncode, 0)


if __name__ == "__main__":
    unittest.main()
