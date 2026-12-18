#!/usr/bin/env python3
"""A scripted fake model server for harness adapter tests (#3075). It uses no model, no key and no network beyond loopback.

    fake_model_server.py --script FILE [--port N] [--log FILE]

It serves an OpenAI-compatible chat endpoint (POST /v1/chat/completions, streaming or not, and GET /v1/models) that a
coding-agent harness such as omp or Pi can use as its model. Each reply comes from a script, so a harness runs a real
session while the test controls every word and tool call the "model" produces, and reads back exactly what the harness and
its extension sent. It binds 127.0.0.1 only. On start it prints one JSON line, {"host": ..., "port": ...}, and flushes it.

Script (JSON):
    {"model": "fake-model",
     "aux": turn,
     "default": [turn, ...],
     "conversations": [{"match": "worker-1", "turns": [turn, ...]}, ...]}
A request picks its conversation by the first entry of "conversations" whose "match" text occurs in the request's system
prompt plus its first user message; with no match it uses "default"; with neither it is refused. The turn to answer is the
number of assistant messages already in the request, so the server keeps no state and the same request always gets the
same answer. A turn is {"text": "...", "tool_calls": [{"name": "bash", "arguments": {...}}], "usage": {"prompt_tokens": N,
"completion_tokens": N}, "delay_ms": N}; it needs text or tool_calls. A turn with tool calls ends with finish_reason
"tool_calls", any other with "stop". Without "usage" the counts are the words in the request and in the reply.

"aux" is one more turn that answers every request with no tools (omp sends a handful of tiny tool-less requests, with no
system prompt, before its real session; they must not use up the scripted turns). Such a request is logged with aux true.

A request the script cannot answer (past its end, no matching conversation, not JSON) gets a 400 whose message starts with
"unscripted request", at once, never a hang. With --log, every request is appended to FILE as one JSON line: time, path,
stream, model, conversation, turn, system prompt text, tool names, all messages, and the refusal when there was one.

The server ends on SIGTERM or SIGINT (exit 0), and when its parent process ends, so a test that dies leaves nothing behind."""
import argparse
import json
import os
import re
import signal
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HOST = "127.0.0.1"


class ScriptError(Exception):
    pass


def load_script(path):
    try:
        with open(path) as f:
            script = json.load(f)
    except (OSError, ValueError) as e:
        raise ScriptError("script %s: %s" % (path, e))
    if not isinstance(script, dict):
        raise ScriptError("script %s: the top level must be an object" % path)
    for where, turns in all_turn_lists(script):
        for i, turn in enumerate(turns):
            check_turn(where, i, turn)
    if "aux" in script:
        check_turn("aux", 0, script["aux"])
    return script


def all_turn_lists(script):
    default = script.get("default", [])
    if not isinstance(default, list):
        raise ScriptError("script: default must be a list of turns")
    yield "default", default
    convs = script.get("conversations", [])
    if not isinstance(convs, list):
        raise ScriptError("script: conversations must be a list")
    for n, conv in enumerate(convs):
        if not isinstance(conv, dict) or not isinstance(conv.get("match"), str) or not isinstance(conv.get("turns"), list):
            raise ScriptError("script: conversation %d needs a match text and a list of turns" % n)
        yield "conversation %d" % n, conv["turns"]


def check_turn(where, i, turn):
    label = "script: %s turn %d" % (where, i)
    if not isinstance(turn, dict):
        raise ScriptError("%s must be an object" % label)
    calls = turn.get("tool_calls")
    if not turn.get("text") and not calls:
        raise ScriptError("%s needs text or tool_calls" % label)
    for c in calls or []:
        if not isinstance(c, dict) or not isinstance(c.get("name"), str):
            raise ScriptError("%s has a tool call without a name" % label)
        if not isinstance(c.get("arguments", {}), (dict, str)):
            raise ScriptError("%s has tool call arguments that are neither an object nor a string" % label)
    usage = turn.get("usage")
    if usage is not None and not (isinstance(usage, dict) and all(isinstance(v, int) for v in usage.values())):
        raise ScriptError("%s has usage that is not an object of integers" % label)


def content_text(content):
    """The text of a message content: a string, or a list of parts of which the text parts are joined by newlines."""
    if content is None:
        return ""
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        return "\n".join(p.get("text", "") for p in content if isinstance(p, dict) and p.get("type", "text") == "text")
    return str(content)


def system_text(messages):
    return "\n".join(content_text(m.get("content")) for m in messages if m.get("role") in ("system", "developer"))


def first_user_text(messages):
    for m in messages:
        if m.get("role") == "user":
            return content_text(m.get("content"))
    return ""


def tool_names(tools):
    names = []
    for t in tools or []:
        if isinstance(t, dict):
            names.append((t.get("function") or t).get("name"))
    return names


def words(text):
    return len(text.split())


def arguments_text(call):
    args = call.get("arguments", {})
    return args if isinstance(args, str) else json.dumps(args)


def pieces(text):
    """Pieces that join back to the text exactly: each word with the white space after it."""
    return re.findall(r"\S+\s*|\s+", text)


class State:
    def __init__(self, script, log_path):
        self.script = script
        self.model = script.get("model", "fake-model")
        self.log_path = log_path
        self.lock = threading.Lock()

    def log(self, entry):
        if not self.log_path:
            return
        with self.lock, open(self.log_path, "a") as f:
            f.write(json.dumps(entry) + "\n")

    def pick(self, messages):
        """(conversation label, turns) for a request, or a refusal message."""
        haystack = system_text(messages) + "\n" + first_user_text(messages)
        for n, conv in enumerate(self.script.get("conversations", [])):
            if conv["match"] in haystack:
                return "conversation %d" % n, conv["turns"], None
        if "default" in self.script:
            return "default", self.script["default"], None
        return None, None, "unscripted request: no conversation matches this prompt and the script has no default"


class Handler(BaseHTTPRequestHandler):
    server_version = "fake-model-server"

    def log_message(self, *_):
        pass

    def send_json(self, status, body):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def refuse(self, entry, message):
        entry["refused"] = message
        self.server.state.log(entry)
        self.send_json(400, {"error": {"message": message, "type": "invalid_request_error"}})

    def do_GET(self):
        if self.path.split("?")[0] in ("/v1/models", "/models"):
            return self.send_json(200, {"object": "list", "data": [
                {"id": self.server.state.model, "object": "model", "owned_by": "fake-model-server"}]})
        if self.path == "/health":
            return self.send_json(200, {"ok": True})
        self.send_json(404, {"error": {"message": "not found: " + self.path}})

    def do_POST(self):
        path = self.path.split("?")[0]
        entry = {"ts": time.time(), "path": path, "stream": None, "model": None, "conversation": None, "turn": None,
                 "aux": False, "system": None, "tools": None, "messages": None}
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length else b""
        if path not in ("/v1/chat/completions", "/chat/completions"):
            return self.send_json(404, {"error": {"message": "not found: " + path}})
        try:
            body = json.loads(raw.decode())
            if not isinstance(body, dict) or not isinstance(body.get("messages"), list):
                raise ValueError("the body must be an object with a messages list")
        except ValueError as e:
            return self.refuse(entry, "unscripted request: the body is not a chat request (%s)" % e)
        messages = [m for m in body["messages"] if isinstance(m, dict)]
        entry.update(stream=bool(body.get("stream")), model=body.get("model"), system=system_text(messages),
                     tools=tool_names(body.get("tools")), messages=messages,
                     turn=sum(1 for m in messages if m.get("role") == "assistant"))
        aux = self.server.state.script.get("aux")
        if aux and not entry["tools"]:
            entry["aux"] = True
            self.server.state.log(entry)
            return self.reply(body, messages, aux, entry["turn"])
        label, turns, refusal = self.server.state.pick(messages)
        entry["conversation"] = label
        if refusal:
            return self.refuse(entry, refusal)
        if entry["turn"] >= len(turns):
            return self.refuse(entry, "unscripted request: turn %d is past the end of %s (%d turns)" % (
                entry["turn"], label, len(turns)))
        self.server.state.log(entry)
        turn = turns[entry["turn"]]
        if turn.get("delay_ms"):
            time.sleep(turn["delay_ms"] / 1000.0)
        self.reply(body, messages, turn, entry["turn"])

    def reply(self, body, messages, turn, index):
        state = self.server.state
        text = turn.get("text") or ""
        calls = [{"id": "call_%d_%d" % (index, i), "type": "function",
                  "function": {"name": c["name"], "arguments": arguments_text(c)}}
                 for i, c in enumerate(turn.get("tool_calls") or [])]
        usage = turn.get("usage")
        if usage is None:
            usage = {"prompt_tokens": sum(words(content_text(m.get("content"))) for m in messages),
                     "completion_tokens": words(text) + sum(words(c["function"]["arguments"]) for c in calls)}
        usage = {"prompt_tokens": usage.get("prompt_tokens", 0), "completion_tokens": usage.get("completion_tokens", 0)}
        usage["total_tokens"] = usage["prompt_tokens"] + usage["completion_tokens"]
        finish = "tool_calls" if calls else "stop"
        base = {"id": "chatcmpl-fake-%d" % index, "created": int(time.time()), "model": state.model}
        if not body.get("stream"):
            message = {"role": "assistant", "content": text or None}
            if calls:
                message["tool_calls"] = calls
            return self.send_json(200, {**base, "object": "chat.completion", "usage": usage,
                                        "choices": [{"index": 0, "message": message, "finish_reason": finish}]})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Connection", "close")
        self.end_headers()

        def chunk(delta, finish_reason=None, extra=None):
            payload = {**base, "object": "chat.completion.chunk",
                       "choices": [{"index": 0, "delta": delta, "finish_reason": finish_reason}], **(extra or {})}
            self.wfile.write(("data: %s\n\n" % json.dumps(payload)).encode())
            self.wfile.flush()
        chunk({"role": "assistant", "content": ""})
        for p in pieces(text):
            chunk({"content": p})
        for i, c in enumerate(calls):
            chunk({"tool_calls": [{"index": i, "id": c["id"], "type": "function",
                                   "function": {"name": c["function"]["name"], "arguments": ""}}]})
            args = c["function"]["arguments"]
            for j in range(0, len(args), 16):
                chunk({"tool_calls": [{"index": i, "function": {"arguments": args[j:j + 16]}}]})
        chunk({}, finish, {"usage": usage})
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()


def watch_parent(original):
    """End the process when the parent that started it ends (the parent id changes), so nothing is left behind."""
    while True:
        time.sleep(0.2)
        if os.getppid() != original:
            os._exit(0)


def main(argv=None):
    ap = argparse.ArgumentParser(description="a scripted fake model server (OpenAI-compatible, loopback only)")
    ap.add_argument("--script", required=True, help="the JSON script")
    ap.add_argument("--port", type=int, default=0, help="the port (default: a free one)")
    ap.add_argument("--log", help="append every request to this file as JSON lines")
    a = ap.parse_args(argv)
    try:
        script = load_script(a.script)
    except ScriptError as e:
        print(e, file=sys.stderr)
        return 2
    try:
        server = ThreadingHTTPServer((HOST, a.port), Handler)
    except OSError as e:
        print("cannot listen on port %d: %s" % (a.port, e), file=sys.stderr)
        return 2
    server.daemon_threads = True
    server.state = State(script, a.log)
    threading.Thread(target=watch_parent, args=(os.getppid(),), daemon=True).start()

    def stop(*_):
        threading.Thread(target=server.shutdown, daemon=True).start()
    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)
    print(json.dumps({"host": HOST, "port": server.server_address[1]}), flush=True)
    server.serve_forever()
    server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
