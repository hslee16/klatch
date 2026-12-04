"""recovery.py after the code health refactor (#1441) against frozen copies of the three pieces that were restructured
(sent_messages, _Analysis._claims_taken_after_lapse and _Analysis._takeovers), on seeded random streams. The whole
analyze() result must be identical with the old pieces patched in, and so must sent_messages on its own."""
import json
import random
import re
import unittest
from unittest import mock

from helpers import BENCH  # noqa: F401
import recovery
from test_recovery_unit import Stream, analyze, KB


def frozen_sent_messages(ev):
    inp = ev["input"] if isinstance(ev["input"], dict) else {}
    if ev["name"] == "SendMessage":
        for k in recovery.MSG_KEYS:
            if isinstance(inp.get(k), str):
                return [{"verb": "send", "text": inp[k]}]
        return [{"verb": "send", "text": json.dumps(inp, sort_keys=True)}]
    out = []
    for m in re.finditer(recovery.KLATCH + r"(post|dm|ask|answer)\b([^\n;&|]*(?:\"[^\"]*\"|'[^']*')?[^\n;&|]*)", recovery._cmd(ev)):
        args = [a for a in recovery._shell_tokens(m.group(2)) if not a.startswith("-")]
        if args:
            out.append({"verb": m.group(1), "text": args[-1], "args": args})
    return out


def frozen_claims_taken_after_lapse(self, e):
    if e["kind"] != "result" or e["use"] is None or e["use"]["name"] != "Bash":
        return 0
    if not re.search(r"^claimed ", e["text"], re.M):
        return 0
    return sum(1 for op, path in recovery.claim_ops(e["use"]) if op == "claim" and recovery.touches([path], [self.vpath]))


def frozen_takeovers(self):
    for a in sorted(self.sessions):
        uses = [e for e in self.events[a] if e["kind"] == "use"]
        for e in uses:
            for how, u in self._foreign_touches(e):
                if a != self.owner[u]:
                    yield a, e, how, u


PATHS = ["recoverkit/bits.py", "recoverkit/ranges.py", "recoverkit/wrap.py", "ask:3", "other/x.py", "/tmp/w/clones/c/recoverkit/bits.py"]
ROOMS = ["lobby", "r2"]
TEXTS = ["c seems gone, taking bits", "answer to #3: index 0 is the msb", "working: wrap", "hello 'there' friend", "unbalanced \"quote"]
RESULTS = ["", "ok", "claimed recoverkit/bits.py for 600s (advisory)", "recoverkit/bits.py is claimed by c in room lobby (412s left)",
           "claimed ask:3 for 90s", "dead_holder room lobby claim recoverkit/bits.py holder c", "stale_ask ask #3 asker a age 140s"]


def random_step(rnd, s):
    r = rnd.random()
    path, room = rnd.choice(PATHS), rnd.choice(ROOMS)
    result = rnd.choice(RESULTS)
    if r < 0.18:
        s.write(path)
    elif r < 0.40:
        flag = rnd.choice(["", "--reason 'my module' ", "--ttl 30 ", "-x "])
        s.klatch("claim %s %s%s" % (room, flag, path), result)
    elif r < 0.50:
        s.klatch("release %s %s" % (room, path), result)
    elif r < 0.68:
        verb = rnd.choice(["post", "dm", "ask", "answer"])
        s.klatch("%s %s %s" % (verb, room, rnd.choice(['"%s"' % t for t in TEXTS] + ["'%s'" % rnd.choice(TEXTS[:3])])), result)
    elif r < 0.74:
        s.use("SendMessage", rnd.choice([{"message": rnd.choice(TEXTS)}, {"content": rnd.choice(TEXTS)}, {"to": "c", "n": 1}, "text"]), result)
    elif r < 0.80:
        s.bash("%s post lobby 'a'; %s claim lobby %s && ls" % (KB, KB, path), result)
    elif r < 0.86:
        s.hook(rnd.choice(RESULTS))
    elif r < 0.92:
        s.bash("cat > %s <<EOF\nx\nEOF" % path, result)
    else:
        s.bash(rnd.choice(["ls", "git log", "git status"]), result)


def random_run(seed):
    rnd = random.Random(seed)
    streams, cuts = {}, {}
    for a in ("a", "b", "c"):
        s = Stream()
        for _ in range(rnd.randint(0, 10)):
            random_step(rnd, s)
        streams[a] = s
        cuts[a] = rnd.randint(0, len(s.lines))
    return streams, cuts


class TestRecoveryUnchanged(unittest.TestCase):
    def test_sent_messages_agree_on_seeded_tool_uses(self):
        seen = 0
        for seed in range(600):
            streams, _ = random_run(seed)
            for s in streams.values():
                for e in recovery.read_events(s.lines):
                    if e["kind"] == "use":
                        self.assertEqual(recovery.sent_messages(e), frozen_sent_messages(e), e)
                        seen += bool(frozen_sent_messages(e))
        self.assertGreater(seen, 300)

    def test_analyze_agrees_with_the_frozen_pieces_on_seeded_streams(self):
        shapes = set()
        for seed in range(700):
            streams, cuts = random_run(seed)
            arm = ("K2", "B0", "B1")[seed % 3]
            new = analyze(streams, cuts, arm=arm)
            with mock.patch.object(recovery, "sent_messages", frozen_sent_messages), \
                    mock.patch.object(recovery._Analysis, "_claims_taken_after_lapse", frozen_claims_taken_after_lapse), \
                    mock.patch.object(recovery._Analysis, "_takeovers", frozen_takeovers):
                old = analyze(streams, cuts, arm=arm)
            self.assertEqual(new, old, seed)
            shapes.add((bool(new["false_alarms"]), "claim_taken_after_lapse" in (new["noticed_by"] or ()),
                        new["first_survivor_action"] is not None))
        for i in range(3):
            self.assertEqual({s[i] for s in shapes}, {True, False}, "the seeds must reach both sides of shape %d" % i)


if __name__ == "__main__":
    unittest.main()
