#!/usr/bin/env python3
"""A scripted stand-in for `pi` / `omp` in the tests of pidriver.py (#3082). No model and no network beyond loopback: it
reads the model file the driver wrote into its private HOME, asks that server (fake_model_server.py) for turns, runs each
bash tool call, and prints `--mode json` `message_end` lines with the server's usage."""
import json
import os
import subprocess
import sys
import urllib.request


def base_url():
    pi = os.path.join(os.environ["HOME"], ".pi", "agent", "models.json")
    if os.path.exists(pi):
        with open(pi) as f:
            return json.load(f)["providers"]["local"]["baseUrl"]
    with open(os.path.join(os.environ["HOME"], ".omp", "agent", "models.yml")) as f:
        for line in f:
            if line.strip().startswith("baseUrl:"):
                return json.loads(line.split(":", 1)[1].strip())
    raise SystemExit("no model file")


def main(argv):
    if argv == ["--version"]:
        print("fake-harness 1.0")
        return 0
    model = argv[argv.index("--model") + 1].split("/", 1)[1]
    ext = argv[argv.index("-e") + 1] if "-e" in argv else None
    with open("seen-%s.json" % os.getpid(), "w") as f:
        json.dump({"argv": argv, "extension_exists": bool(ext and os.path.isfile(ext)),
                   "klatch_env": sorted(k for k in os.environ if k.startswith("KLATCH"))}, f)
    messages = [{"role": "user", "content": argv[-1]}]
    tools = [{"type": "function", "function": {"name": "bash", "parameters": {"type": "object"}}}]
    while True:
        body = json.dumps({"model": model, "messages": messages, "tools": tools}).encode()
        req = urllib.request.Request(base_url() + "/chat/completions", body, {"Content-Type": "application/json"})
        with urllib.request.urlopen(req, timeout=30) as r:
            reply = json.load(r)
        message, usage = reply["choices"][0]["message"], reply["usage"]
        messages.append(message)
        print(json.dumps({"type": "message_end", "message": {"role": "assistant", "usage": {
            "input": usage["prompt_tokens"], "output": usage["completion_tokens"], "cacheRead": 0, "cacheWrite": 0}}}),
            flush=True)
        calls = message.get("tool_calls") or []
        if not calls:
            return 0
        for call in calls:
            command = json.loads(call["function"]["arguments"])["command"]
            p = subprocess.run(["bash", "-c", command], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                               stderr=subprocess.STDOUT, text=True)
            messages.append({"role": "tool", "tool_call_id": call["id"], "content": p.stdout})


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
