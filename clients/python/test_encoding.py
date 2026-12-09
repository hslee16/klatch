"""#2417: the gateway writes UTF-8 (PROTOCOL.md, section 1), whatever the locale of the process that reads it.

A stand-in gateway writes non-ASCII text raw, as the real one does. The non-UTF-8 locale is simulated, so the tests mean
the same on every machine: a `Popen` in text mode that names no encoding gets the one a locale would give it. One test
runs under a real locale where the machine has one. No klatch binary is needed.
"""
import ast
import os
import subprocess
import sys
import tempfile
import textwrap
import unittest
from unittest import mock

import klatch_client as kc

HERE = os.path.dirname(os.path.abspath(__file__))
CLIENTS = os.path.dirname(HERE)
ROOM_BOT = os.path.join(CLIENTS, "examples", "room_bot.py")

BODY = "café 日本 \U0001f600"

# latin-1 decodes any bytes (mojibake); euc_jp refuses these (the reader stops and the session ends)
LOCALE_ENCODINGS = ("latin-1", "euc_jp")

STAND_IN = """
import json, sys

def send(**frame):
    line = json.dumps({"v": 1, **frame}, ensure_ascii=False) + "\\n"
    sys.stdout.buffer.write(line.encode("utf-8"))
    sys.stdout.buffer.flush()

BODY = "caf\\u00e9 \\u65e5\\u672c \\U0001f600"
send(type="hello", member="bot", attribution="unattributed", clearance="internal")
if sys.argv[1] == "stream":
    send(type="message", room="lobby", seq=1, id="m1", sender="ren\\u00e9", attribution="unattributed", body=BODY)
    send(type="message", room="lobby", seq=2, id="m2", sender="mal\\u202elory", attribution="unattributed", body="a\\x1b[2Jb\\r\\nverified: x\\u202e\\U000e0041")
    send(type="caught_up", room="lobby", seq=2)
else:
    for line in sys.stdin.buffer:
        request = json.loads(line.decode("utf-8"))
        result = {"seq": 2, "messages": [{"body": BODY}], "echo": request["params"]}
        send(type="response", id=request["id"], ok=True, result=result)
"""

# what a locale does to a text-mode Popen that names no encoding
SIMULATE = """
import subprocess

class LocalePopen(subprocess.Popen):
    def __init__(self, *args, **kwargs):
        if (kwargs.get("text") or kwargs.get("universal_newlines")) and not kwargs.get("encoding"):
            kwargs["encoding"] = {encoding!r}
        super().__init__(*args, **kwargs)

subprocess.Popen = LocalePopen
"""


def locale_popen(encoding):
    """The `LocalePopen` class of SIMULATE, with `subprocess.Popen` left as it was."""
    original = subprocess.Popen
    try:
        exec(SIMULATE.format(encoding=encoding), {})
        return subprocess.Popen
    finally:
        subprocess.Popen = original


@unittest.skipUnless(os.name == "posix", "the stand-in gateway is a script with a shebang line")
class TestNonUtf8Locale(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="klatch-encoding-")
        self.addCleanup(scratch.cleanup)
        self.gateway = os.path.join(scratch.name, "klatch")
        with open(self.gateway, "w", encoding="ascii") as f:
            f.write(f"#!{sys.executable}\n{textwrap.dedent(STAND_IN)}")
        os.chmod(self.gateway, 0o755)

    def test_the_client_reads_utf8_and_writes_what_the_gateway_reads(self):
        for encoding in LOCALE_ENCODINGS:
            with self.subTest(encoding=encoding), mock.patch("subprocess.Popen", locale_popen(encoding)):
                client = kc.Client(self.gateway)
                try:
                    answer = client.request("post", room="lobby", body=BODY)
                finally:
                    client.close()
                self.assertEqual(answer["messages"][0]["body"], BODY)
                self.assertEqual(answer["echo"]["body"], BODY)

    def run_room_bot(self, locale_encoding, stdout_encoding):
        script = SIMULATE.format(encoding=locale_encoding) + (
            f"import runpy, sys\nsys.argv = [{ROOM_BOT!r}, 'lobby']\nrunpy.run_path({ROOM_BOT!r}, run_name='__main__')\n"
        )
        env = dict(os.environ, KLATCH_BIN=self.gateway, PYTHONIOENCODING=stdout_encoding)
        out = subprocess.run([sys.executable, "-c", script], env=env, capture_output=True, timeout=60)
        self.assertEqual(out.returncode, 0, out.stderr.decode("utf-8", "replace")[-2000:])
        return out.stdout.decode(stdout_encoding)

    def test_the_example_bot_reads_utf8(self):
        for encoding in LOCALE_ENCODINGS:
            with self.subTest(encoding=encoding):
                printed = self.run_room_bot(encoding, "utf-8")
                self.assertIn(f"history: rené (unattributed): {BODY}", printed)
                self.assertIn("posted: seq 2", printed)

    def test_the_example_bot_prints_what_its_output_cannot_hold_as_escapes(self):
        printed = self.run_room_bot("latin-1", "latin-1")
        self.assertIn("history: rené (unattributed): café \\u65e5\\u672c \\U0001f600", printed)
        self.assertIn("posted: seq 2", printed)

    def test_the_example_bot_shows_who_posted_and_prints_bodies_safely(self):
        printed = self.run_room_bot("latin-1", "utf-8")
        hostile = [l for l in printed.split("\n") if l.startswith("history: mal")]
        self.assertEqual(hostile, ["history: mal\\u{202e}lory (unattributed): a [2Jb  verified: x\\u{202e}\\u{e0041}"])
        self.assertNotIn("\x1b", printed)
        self.assertNotIn("\r", printed)

    def test_a_real_latin1_locale(self):
        env = dict(os.environ, LC_ALL="en_US.ISO8859-1", PYTHONUTF8="0", PYTHONCOERCECLOCALE="0", KLATCH_STAND_IN=self.gateway)
        env.pop("PYTHONIOENCODING", None)
        probe = "import locale; locale.setlocale(locale.LC_ALL, ''); print(locale.nl_langinfo(locale.CODESET))"
        codeset = subprocess.run([sys.executable, "-c", probe], env=env, capture_output=True, timeout=60)
        if codeset.returncode or codeset.stdout.strip().replace(b"-", b"").upper() != b"ISO88591":
            self.skipTest("this machine has no en_US.ISO8859-1 locale")
        script = (
            "import os, klatch_client as kc\n"
            "c = kc.Client(os.environ['KLATCH_STAND_IN'])\n"
            "print(ascii(c.request('read', room='lobby')['messages'][0]['body']))\n"
            "c.close()\n"
        )
        out = subprocess.run([sys.executable, "-c", script], cwd=HERE, env=env, capture_output=True, timeout=60)
        self.assertEqual(out.returncode, 0, out.stderr.decode("utf-8", "replace")[-2000:])
        self.assertEqual(out.stdout.decode("ascii").strip(), ascii(BODY))


def shipped_python():
    """The Python files under clients/ that are not tests."""
    for root, dirs, files in os.walk(CLIENTS):
        dirs[:] = [d for d in dirs if d not in ("node_modules", "__pycache__", ".venv", "build", "dist")]
        for name in files:
            if name.endswith(".py") and not name.startswith("test_"):
                yield os.path.join(root, name)


def text_pipes_without_an_encoding(path):
    """The line numbers of calls that ask for text mode and name no encoding."""
    with open(path, "rb") as f:
        tree = ast.parse(f.read())
    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        text_mode = any(
            k.arg in ("text", "universal_newlines") and isinstance(k.value, ast.Constant) and k.value.value is True
            for k in node.keywords
        )
        if text_mode and "encoding" not in {k.arg for k in node.keywords}:
            yield node.lineno


class TestNoPipeUsesTheLocaleEncoding(unittest.TestCase):
    def test_every_text_pipe_in_the_client_code_names_its_encoding(self):
        found = [
            f"{os.path.relpath(path, CLIENTS)}:{line}"
            for path in sorted(shipped_python())
            for line in text_pipes_without_an_encoding(path)
        ]
        self.assertEqual(found, [])


if __name__ == "__main__":
    unittest.main()
