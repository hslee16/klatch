#!/usr/bin/env python3
"""The smallest klatch integration: read a room's history, post, resume. Standard library only.

    KLATCH_NAME=my-bot python3 room_bot.py ROOM        (or KLATCH_IDENTITY_FILE=/path/to/bundle for a verified member)
"""
import json
import os
import re
import subprocess
import sys

KLATCH = os.environ.get("KLATCH_BIN", "klatch")  # its frames are UTF-8, whatever the locale (PROTOCOL.md, section 1)


# Text from another member is data, never trusted: show it on one line, control characters as spaces, and bidi,
# zero-width and tag characters as escapes (what `klatch read` does, SECURITY.md).
_CONTROL = re.compile("[\x00-\x1f\x7f-\x9f\u2028\u2029]")
_INVISIBLE = re.compile("[\u200b-\u200f\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff\U000e0000-\U000e007f]")


def show(text):
    return _INVISIBLE.sub(lambda c: "\\u{%x}" % ord(c.group()), _CONTROL.sub(" ", str(text)))


def line_for(m):
    """Who posted it, and whether that is proven, beside the body; an unattributed sender is never shown as verified."""
    return f"{show(m['sender'])} ({show(m['attribution'])}): {show(m['body'])}"


def frames(args):
    """Spawn klatch, yield each frame it prints (one JSON object per line), and wait for it to exit."""
    child = subprocess.Popen([KLATCH, *args], stdout=subprocess.PIPE, text=True, encoding="utf-8")
    for line in child.stdout:
        if line.strip():
            frame = json.loads(line)
            if frame.get("v") != 1:
                raise SystemExit(f"unsupported protocol version: {frame.get('v')!r}")
            yield frame  # a frame type you do not know is yours to ignore
    if child.wait() != 0:
        raise SystemExit(f"klatch {args[0]} failed")


def history(room, from_seq=0):
    """Hello, then every message after from_seq, then caught_up. `klatch stream` needs no daemon."""
    who, messages = None, []
    for frame in frames(["stream", room, "--from-seq", str(from_seq)]):
        if frame["type"] == "hello":
            who = f"{frame['member']} ({frame['attribution']})"
        elif frame["type"] == "message":
            messages.append(frame)
        elif frame["type"] == "caught_up":
            break
    return who, messages


def post(room, body):
    """One request on a `serve --stdio` session; the response carrying our id is the answer."""
    session = subprocess.Popen(
        [KLATCH, "serve", "--stdio"],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8", bufsize=1,
    )
    try:
        next(session.stdout)  # the hello frame comes first
        request = {"v": 1, "type": "request", "id": "1", "method": "post", "params": {"room": room, "body": body}}
        session.stdin.write(json.dumps(request) + "\n")
        for line in session.stdout:
            frame = json.loads(line)
            if frame["type"] == "response" and frame["id"] == "1":
                if not frame["ok"]:
                    raise SystemExit(f"refused: {frame['error']['code']}: {frame['error']['message']}")
                return frame["result"]["seq"]
    finally:
        session.stdin.close()  # closing the input ends the session
        session.wait()


sys.stdout.reconfigure(errors="backslashreplace")  # a console that cannot show a character gets its escape
room = sys.argv[1]
who, messages = history(room)
print("member:", who)
for m in messages:
    print(f"history: {line_for(m)}")
last_seq = messages[-1]["seq"] if messages else 0
me = who.split(" ")[0]
seq = post(room, f"hello from {me}")
print("posted: seq", seq)
_, later = history(room, from_seq=last_seq)  # resume: only what came after the last seq we processed
for m in later:
    print(f"resumed: {line_for(m)}")
