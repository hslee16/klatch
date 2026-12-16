"""Tests for proto/scripts/integrator-shadow.py (#1412): the dry-run integrator and its comparison.

Pure tests of the decision engine, the gh-watch log parser and the comparison, plus the `run` command against a FAKE
klatch (a shell script that records its calls) in a temp dir. Nothing here touches GitHub, a real klatch home or ~/.klatch."""
import importlib.util
import os
import random
import stat
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PATH = os.path.join(HERE, "integrator-shadow.py")
spec = importlib.util.spec_from_file_location("shadow", PATH)
S = importlib.util.module_from_spec(spec)
spec.loader.exec_module(S)


def put(path, text):
    with open(path, "w") as f:
        f.write(text)


def get(path):
    with open(path) as f:
        return f.read()


def ev(kind, pr=None, t=0, **kw):
    d = {"kind": kind, "pr": pr, "t": t}
    d.update(kw)
    return d


def run_events(events):
    sh = S.Shadow()
    out = []
    for e in events:
        out.extend(sh.feed(e))
    return out, sh


def lines(decisions):
    return [S.render(d) for d in decisions]


class DecideTests(unittest.TestCase):
    def test_ready_queues_claims_and_would_merge(self):
        out, _ = run_events([ev("ready", 7)])
        self.assertEqual(lines(out), ["would: queue #7 position 1", "would: claim merge:main", "would: merge #7"])

    def test_second_ready_waits_for_the_first_merge(self):
        out, _ = run_events([ev("ready", 7), ev("ready", 8)])
        self.assertEqual(lines(out)[-1], "would: queue #8 position 1")
        self.assertNotIn("would: merge #8", lines(out))

    def test_merged_advances_the_queue_then_releases(self):
        out, _ = run_events([ev("ready", 7), ev("ready", 8), ev("merged", 7), ev("merged", 8)])
        tail = lines(out)
        self.assertIn("would: merge #8", tail)
        self.assertEqual(tail[-1], "would: release merge:main")
        self.assertEqual(tail.count("would: claim merge:main"), 1)

    def test_checks_failed_holds_a_queued_pr(self):
        out, _ = run_events([ev("ready", 7), ev("ready", 8), ev("checks_failed", 8)])
        self.assertIn("would: hold #8 checks-failed", lines(out))

    def test_conflict_holds_and_ready_again_requeues(self):
        out, _ = run_events([ev("ready", 7), ev("ready", 8), ev("conflict", 8), ev("merged", 7), ev("ready", 8)])
        got = lines(out)
        self.assertIn("would: hold #8 conflict", got)
        self.assertEqual(got[-1], "would: merge #8")

    def test_checks_failed_after_merge_decision_is_ignored(self):
        out, _ = run_events([ev("ready", 7), ev("checks_failed", 7)])
        self.assertNotIn("would: hold #7 checks-failed", lines(out))

    def test_main_red_holds_queue_and_reverts_last_merge_once(self):
        out, _ = run_events([ev("ready", 7), ev("merged", 7), ev("main_red", sha="abc1234"),
                             ev("main_red", sha="abc1234"), ev("ready", 8)])
        got = lines(out)
        self.assertEqual(got.count("would: revert #7 main-red"), 1)
        self.assertEqual(got.count("would: hold queue main-red"), 1)
        self.assertNotIn("would: merge #8", got)

    def test_merged_revert_resumes_the_queue(self):
        out, _ = run_events([ev("ready", 7), ev("merged", 7), ev("main_red", sha="abc1234"),
                             ev("ready", 8), ev("merged", 9, revert_of=7)])
        got = lines(out)
        self.assertEqual(got[-3:], ["would: resume queue", "would: claim merge:main", "would: merge #8"])

    def test_main_red_without_a_known_merge_only_holds(self):
        out, _ = run_events([ev("main_red", sha="abc1234")])
        self.assertEqual(lines(out), ["would: hold queue main-red"])

    def test_closed_pr_leaves_the_queue(self):
        out, _ = run_events([ev("ready", 7), ev("ready", 8), ev("closed", 8), ev("merged", 7)])
        self.assertEqual(lines(out)[-1], "would: release merge:main")

    def test_decision_lines_are_fixed_templates_of_integers(self):
        out, _ = run_events([ev("ready", 7), ev("checks_failed", 7), ev("main_red", sha="x"), ev("conflict", 3)])
        for line in lines(out):
            self.assertRegex(line, r"^would: (claim merge:main|release merge:main|resume queue|hold queue main-red|"
                                   r"queue #\d+ position \d+|merge #\d+|revert #\d+ main-red|"
                                   r"hold #\d+ (checks-failed|conflict))$")


class ParseTests(unittest.TestCase):
    T = "2026-12-03T10:00:00Z "

    def parse(self, text):
        return S.parse_watch_line(self.T + text)

    def test_merged(self):
        e = self.parse("INFO PR #12 merged by alice: Add a thing (alee/12-thing)")
        self.assertEqual((e["kind"], e["pr"], e.get("revert_of")), ("merged", 12, None))

    def test_revert_merge_names_the_reverted_pr(self):
        e = self.parse("INFO PR #30 merged by alice: Revert PR #12 (main went red) (revert-12)")
        self.assertEqual((e["kind"], e["pr"], e["revert_of"]), ("merged", 30, 12))

    def test_revert_opened(self):
        e = self.parse("INFO PR #30 opened by alice: Revert PR #12 (main went red) (revert-12)")
        self.assertEqual((e["kind"], e["pr"], e["revert_of"]), ("revert_opened", 30, 12))

    def test_a_revert_title_alone_is_not_a_klatch_revert(self):
        # #2910: only the integrator's own head branch, revert-<same N>, in this repository, is evidence of a revert
        title = "Revert PR #12 (main went red)"
        for rest in (title, title + " (alice/fix)", title + " (revert-13)", title + " (x/revert-12)",
                     title + " (revert-12x)", title + " (a)(revert-12)", title + " extra (revert-12)",
                     title + " (revert-12) (alice/fix)", title + " (revert-12) from another repository"):
            e = self.parse("INFO PR #30 merged by mallory: " + rest)
            self.assertEqual((e["kind"], e["revert_of"]), ("merged", None), rest)
            self.assertIsNone(self.parse("INFO PR #30 opened by mallory: " + rest), rest)

    def test_conflict_checks_main_red_closed(self):
        self.assertEqual(self.parse("ALERT PR #5 conflicts with main (GitHub mergeable_state dirty): t")["kind"], "conflict")
        e = self.parse("ALERT check test failure on PR #5 (alee/x)")
        self.assertEqual((e["kind"], e["pr"]), ("checks_failed", 5))
        e = self.parse("ALERT workflow CI failure on main at abc1234: main is red")
        self.assertEqual((e["kind"], e["sha"]), ("main_red", "abc1234"))
        self.assertEqual(self.parse("INFO PR #5 closed by bob: t (b)")["kind"], "closed")

    def test_title_text_cannot_forge_an_event(self):
        # a title that looks like a conflict line is still just the merged line
        e = self.parse("INFO PR #5 merged by x: PR #9 conflicts with main (b)")
        self.assertEqual((e["kind"], e["pr"]), ("merged", 5))
        self.assertIsNone(self.parse("INFO issue #5 opened by x: PR #9 merged by y"))
        self.assertIsNone(self.parse("garbage"))

    def test_timestamp_becomes_epoch(self):
        self.assertEqual(self.parse("INFO PR #1 merged by a: t (b)")["t"], 1796292000)

    def test_green_and_new_push(self):
        e = self.parse("INFO required checks green on PR #12 at 0123abc (2 required)")
        self.assertEqual((e["kind"], e["pr"], e["sha"]), ("green", 12, "0123abc"))
        e = self.parse("INFO PR #12 updated (new push) by alice: Add a thing (alee/12-thing)")
        self.assertEqual((e["kind"], e["pr"]), ("updated", 12))

    def test_a_title_cannot_forge_a_green_or_a_push(self):
        self.assertIsNone(self.parse("INFO PR #5 opened by x: required checks green on PR #9 at 0123abc (1 required) (b)"))
        e = self.parse("INFO PR #5 merged by x: required checks green on PR #9 at 0123abc (1 required) (b)")
        self.assertEqual((e["kind"], e["pr"]), ("merged", 5))
        self.assertIsNone(self.parse("INFO issue #5 opened by x: PR #9 updated (new push) by y: t (b)"))
        self.assertIsNone(self.parse("INFO required checks green on PR #9 at not-hex (1 required)"))
        self.assertIsNone(self.parse("INFO required checks green on PR #9 at 0123abc (1 required) extra"))


class GateTests(unittest.TestCase):
    """With --require-green the dry run merges a queued PR only after the watcher wrote its green line (#1337)."""

    def gated(self, events):
        sh = S.Shadow(require_green=True)
        out = []
        for e in events:
            out.extend(sh.feed(e))
        return lines(out), sh

    def test_default_is_unchanged_ready_is_the_stand_in_for_green(self):
        out, _ = run_events([ev("ready", 7)])
        self.assertIn("would: merge #7", lines(out))

    def test_a_ready_pr_waits_for_green_then_merges(self):
        out, _ = self.gated([ev("ready", 7)])
        self.assertEqual(out, ["would: queue #7 position 1"])
        out, _ = self.gated([ev("ready", 7), ev("green", 7, sha="0123abc")])
        self.assertEqual(out, ["would: queue #7 position 1", "would: claim merge:main", "would: merge #7"])

    def test_green_before_ready_is_remembered(self):
        out, _ = self.gated([ev("green", 7, sha="0123abc"), ev("ready", 7)])
        self.assertEqual(out[-1], "would: merge #7")

    def test_a_new_push_takes_the_green_away(self):
        out, _ = self.gated([ev("green", 7, sha="0123abc"), ev("updated", 7), ev("ready", 7)])
        self.assertNotIn("would: merge #7", out)
        out, _ = self.gated([ev("green", 7, sha="0123abc"), ev("updated", 7), ev("green", 7, sha="def4567"),
                             ev("ready", 7)])
        self.assertEqual(out[-1], "would: merge #7")

    def test_the_first_green_pr_in_ready_order_goes_first(self):
        out, _ = self.gated([ev("ready", 7), ev("ready", 8), ev("green", 8, sha="0123abc")])
        self.assertIn("would: merge #8", out)
        self.assertNotIn("would: merge #7", out)

    def test_an_empty_queue_with_no_green_holds_no_claim(self):
        out, _ = self.gated([ev("ready", 7), ev("green", 7, sha="0123abc"), ev("merged", 7)])
        self.assertEqual(out[-1], "would: release merge:main")

    def test_the_gate_is_a_command_line_flag_off_by_default(self):
        self.assertFalse(S.Shadow().require_green)
        a = S.build_parser().parse_args(["run"])
        self.assertFalse(a.require_green)
        self.assertTrue(S.build_parser().parse_args(["run", "--require-green"]).require_green)


def dec(action, pr=None, t=0, **kw):
    d = {"t": t, "action": action, "pr": pr}
    d.update(kw)
    return d


class CompareTests(unittest.TestCase):
    def test_agree_when_would_merge_and_merged(self):
        r = S.compare([dec("merge", 7, 100)], [ev("merged", 7, 160)])
        self.assertEqual((r["agree"], r["disagree"]), (1, 0))
        self.assertIn("#7: agree", S.report(r))

    def test_disagree_when_held_but_merged(self):
        r = S.compare([dec("merge", 7, 1), dec("hold", 7, 2, reason="checks-failed")], [ev("merged", 7, 9)])
        self.assertEqual((r["agree"], r["disagree"]), (0, 1))
        self.assertIn("would hold (checks-failed), merged anyway", S.report(r))

    def test_disagree_when_merged_without_decision(self):
        r = S.compare([], [ev("merged", 7, 9)])
        self.assertEqual(r["disagree"], 1)
        self.assertIn("merged with no decision", S.report(r))

    def test_would_merge_but_closed_disagrees_and_open_is_pending(self):
        r = S.compare([dec("merge", 7), dec("merge", 8)], [ev("closed", 7)])
        self.assertEqual((r["agree"], r["disagree"], r["pending"]), (0, 1, 1))

    def test_hold_and_not_merged_agrees(self):
        r = S.compare([dec("hold", 7, reason="conflict")], [])
        self.assertEqual((r["agree"], r["disagree"]), (1, 0))

    def test_revert_agreement_and_miss(self):
        r = S.compare([dec("revert", 7)], [ev("revert_opened", 30, revert_of=7)])
        self.assertEqual((r["agree"], r["disagree"]), (1, 0))
        r = S.compare([dec("revert", 7)], [])
        self.assertEqual(r["disagree"], 1)
        r = S.compare([], [ev("revert_opened", 30, revert_of=7)])
        self.assertEqual(r["disagree"], 1)

    def test_order_is_reported(self):
        d = [dec("merge", 7, 1), dec("merge", 8, 2)]
        same = S.compare(d, [ev("merged", 7, 5), ev("merged", 8, 6)])
        diff = S.compare(d, [ev("merged", 8, 5), ev("merged", 7, 6)])
        self.assertTrue(same["order_same"])
        self.assertFalse(diff["order_same"])
        self.assertIn("merge order differs", S.report(diff))

    def test_summary_line(self):
        r = S.compare([dec("merge", 7)], [ev("merged", 7, 1), ev("merged", 9, 2), ev("merged", 10, 3)])
        text = S.report(r)
        self.assertEqual(text.splitlines()[-1], "agreement: 1 of 3 (33%)")
        self.assertEqual(S.report(S.compare([], [])).splitlines()[-1], "agreement: no comparable decisions yet")


FAKE_KLATCH = """#!/bin/sh
echo "$*" >> "$FAKE_DIR/calls.log"
case "$1" in
  board) cat "$FAKE_DIR/board.txt" 2> /dev/null ;;
  post) exit "${FAKE_POST_RC:-0}" ;;
esac
exit 0
"""

BOARD = """lobby board
queue (2)
  1. #7 waiting
  2. #8 waiting
other
"""


class RunTests(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix="klatch-shadow-test.")
        self.klatch = os.path.join(self.d, "klatch")
        with open(self.klatch, "w") as f:
            f.write(FAKE_KLATCH)
        os.chmod(self.klatch, os.stat(self.klatch).st_mode | stat.S_IXUSR)
        self.log = os.path.join(self.d, "gh-watch.log")
        self.dec = os.path.join(self.d, "decisions.jsonl")
        with open(os.path.join(self.d, "board.txt"), "w") as f:
            f.write(BOARD)
        self.env = dict(os.environ, FAKE_DIR=self.d, KLATCH_NAME="integrator-dry")

    def tearDown(self):
        subprocess.run(["rm", "-rf", self.d], check=False)

    def run_cli(self, *args, env=None):
        return subprocess.run([sys.executable, "-I", PATH] + list(args), capture_output=True, text=True,
                              env=env or self.env, timeout=60)

    def calls(self):
        try:
            return get(os.path.join(self.d, "calls.log")).splitlines()
        except OSError:
            return []

    def test_run_once_posts_would_lines_and_records_decisions(self):
        put(self.log, "2026-12-03T10:00:00Z INFO PR #7 merged by a: t (b)\n")
        r = self.run_cli("run", "--once", "--from-start", "--klatch", self.klatch, "--watch-log", self.log,
                         "--decisions", self.dec)
        self.assertEqual(r.returncode, 0, r.stderr)
        posts = [c for c in self.calls() if c.startswith("post ")]
        self.assertIn("post lobby would: queue #8 position 1", posts)
        self.assertIn("post lobby would: merge #8", posts)
        self.assertTrue(all(p.startswith("post lobby would: ") for p in posts))
        self.assertIn('"action": "merge"', get(self.dec))

    def test_print_only_posts_nothing(self):
        r = self.run_cli("run", "--once", "--print-only", "--klatch", self.klatch, "--watch-log", self.log,
                         "--decisions", self.dec)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual([c for c in self.calls() if c.startswith("post ")], [])
        self.assertIn("would: merge #7", r.stdout)

    def test_never_calls_anything_but_board_and_post(self):
        self.run_cli("run", "--once", "--klatch", self.klatch, "--watch-log", self.log, "--decisions", self.dec)
        for c in self.calls():
            self.assertRegex(c, r"^(board|post) lobby")

    def test_a_failed_post_is_reported_not_fatal(self):
        env = dict(self.env, FAKE_POST_RC="1")
        r = self.run_cli("run", "--once", "--klatch", self.klatch, "--watch-log", self.log, "--decisions", self.dec,
                         env=env)
        self.assertEqual(r.returncode, 0)
        self.assertIn("post failed", r.stderr)

    def test_compare_command(self):
        put(self.dec, '{"t": 100, "action": "merge", "pr": 7, "reason": null}\n')
        put(self.log, "2026-12-03T10:00:00Z INFO PR #7 merged by a: t (b)\n")
        r = self.run_cli("compare", "--decisions", self.dec, "--watch-log", self.log)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("agreement: 1 of 1 (100%)", r.stdout)

    def test_bad_room_name_is_a_usage_error(self):
        r = self.run_cli("run", "--once", "--room", "a b", "--klatch", self.klatch, "--watch-log", self.log,
                         "--decisions", self.dec)
        self.assertEqual(r.returncode, 2)

    def test_source_has_no_network_gh_or_git_call(self):
        src = get(PATH)
        for word in ("urllib", "http.client", "socket", "requests", '"gh"', "'gh'", '"git"', "GITHUB_TOKEN"):
            self.assertNotIn(word, src, word)

    def test_source_has_no_em_dash(self):
        self.assertNotIn("\u2014", get(PATH))


# ---------------------------------------------------------------------------------------------------------------------
# FROZEN copy of the engine, the comparison, the parser and the queue reader as they were before the #1441 health refactor:
# the differential oracle of OracleTests. Do not edit it; it is test-only and nothing imports it.
# ---------------------------------------------------------------------------------------------------------------------
def old_render(d):
    a, pr = d["action"], d["pr"]
    if a == "queue":
        return "would: queue #%d position %d" % (pr, d["pos"])
    if a == "claim":
        return "would: claim merge:main"
    if a == "release":
        return "would: release merge:main"
    if a == "merge":
        return "would: merge #%d" % pr
    if a == "hold":
        return "would: hold queue main-red" if pr is None else "would: hold #%d %s" % (pr, d["reason"])
    if a == "revert":
        return "would: revert #%d main-red" % pr
    if a == "resume":
        return "would: resume queue"
    raise ValueError(a)


class OldShadow:
    def __init__(self):
        self.queue = []
        self.merging = None
        self.claim = False
        self.merged = []
        self.red = None
        self.reverted = set()
        self.out = []
        self.now = 0

    def _say(self, action, pr=None, reason=None, pos=None):
        d = {"t": self.now, "action": action, "pr": pr, "reason": reason, "pos": pos}
        self.out.append(d)
        return d

    def feed(self, e):
        self.out = []
        self.now = e.get("t", 0)
        getattr(self, "_" + e["kind"], lambda e: None)(e)
        return self.out

    def _ready(self, e):
        n = e["pr"]
        if n in self.queue or n == self.merging or n in self.merged:
            return
        self.queue.append(n)
        self._say("queue", n, pos=len(self.queue))
        self._pump()

    def _pump(self):
        if self.red is not None or self.merging is not None:
            return
        if not self.queue:
            if self.claim:
                self.claim = False
                self._say("release")
            return
        if not self.claim:
            self.claim = True
            self._say("claim")
        self.merging = self.queue.pop(0)
        self._say("merge", self.merging)

    def _hold(self, n, reason):
        if n in self.queue:
            self.queue.remove(n)
            self._say("hold", n, reason)
            self._pump()
            return True
        return False

    def _checks_failed(self, e):
        self._hold(e["pr"], "checks-failed")

    def _conflict(self, e):
        n = e["pr"]
        if self._hold(n, "conflict"):
            return
        if n == self.merging:
            self.merging = None
            self._say("hold", n, "conflict")
            self._pump()

    def _closed(self, e):
        n = e["pr"]
        if n in self.queue:
            self.queue.remove(n)
        if n == self.merging:
            self.merging = None
        self._pump()

    def _merged(self, e):
        n = e["pr"]
        if n in self.queue:
            self.queue.remove(n)
        if n == self.merging:
            self.merging = None
        reverted = e.get("revert_of")
        if reverted is None:
            self.merged.append(n)
        elif self.red is not None:
            self.red = None
            self._say("resume")
        self._pump()

    def _main_red(self, e):
        sha = e.get("sha") or "?"
        if sha == self.red:
            return
        self.red = sha
        self._say("hold", None, "main-red")
        culprit = self.merged[-1] if self.merged else None
        if culprit is not None and culprit not in self.reverted:
            self.reverted.add(culprit)
            self._say("revert", culprit, "main-red")


def old_parse_watch_line(line):
    m = S._LINE.match(line.rstrip("\n"))
    if not m:
        return None
    t, text = S._epoch(m), m.group(7)
    for rx, build in ((S._PR_WORD, S._pr_event),):
        found = rx.match(text)
        if found:
            return build(found, t)
    found = S._CONFLICT.match(text)
    if found:
        return {"kind": "conflict", "pr": int(found.group(1)), "t": t}
    found = S._PR_RED.match(text)
    if found:
        return {"kind": "checks_failed", "pr": int(found.group(1)), "t": t}
    found = S._MAIN_RED.match(text)
    if found:
        return {"kind": "main_red", "pr": None, "sha": found.group(1), "t": t}
    return None


def old_last(decisions, pr):
    mine = [d for d in decisions if d["pr"] == pr and d["action"] in ("merge", "hold")]
    return mine[-1] if mine else None


def old_pr_row(pr, decisions, merged_at, closed):
    last = old_last(decisions, pr)
    if last is None:
        return "disagree", "merged with no decision"
    if last["action"] == "merge":
        if pr in merged_at:
            lag = merged_at[pr] - last["t"]
            how = "after" if lag >= 0 else "before"
            return "agree", "would merge, merged %ds %s the decision" % (abs(lag), how)
        if pr in closed:
            return "disagree", "would merge, closed unmerged"
        return "pending", "would merge, not merged yet"
    if pr in merged_at:
        return "disagree", "would hold (%s), merged anyway" % last["reason"]
    return "agree", "would hold (%s), not merged" % last["reason"]


def old_compare(decisions, actual):
    merged_at = {e["pr"]: e["t"] for e in actual if e["kind"] == "merged" and e.get("revert_of") is None}
    closed = {e["pr"] for e in actual if e["kind"] == "closed" and e["pr"] not in merged_at}
    decided = {d["pr"] for d in decisions if d["pr"] is not None and d["action"] in ("merge", "hold")}
    rows, tally = [], {"agree": 0, "disagree": 0, "pending": 0}
    for pr in sorted(decided | set(merged_at)):
        verdict, text = old_pr_row(pr, decisions, merged_at, closed)
        tally[verdict] += 1
        rows.append((pr, verdict, text))
    would = {d["pr"] for d in decisions if d["action"] == "revert"}
    did = {e["revert_of"] for e in actual if e["kind"] in ("revert_opened", "merged") and e.get("revert_of")}
    for pr in sorted(would | did):
        verdict = "agree" if pr in would and pr in did else "disagree"
        text = ("would revert, reverted" if verdict == "agree" else
                "would revert, none seen" if pr in would else "reverted, no decision")
        tally[verdict] += 1
        rows.append((pr, verdict, "revert: " + text))
    both = [d["pr"] for d in decisions if d["action"] == "merge" and d["pr"] in merged_at]
    seen, would_order = set(), []
    for pr in both:
        if pr not in seen:
            seen.add(pr)
            would_order.append(pr)
    real_order = sorted(would_order, key=lambda p: merged_at[p])
    return {"rows": rows, "agree": tally["agree"], "disagree": tally["disagree"], "pending": tally["pending"],
            "order_same": would_order == real_order, "order_n": len(would_order)}


def old_board_queue(klatch, room):
    try:
        r = subprocess.run(klatch + ["board", room], capture_output=True, timeout=30, check=False,
                           stdin=subprocess.DEVNULL)
    except (OSError, subprocess.SubprocessError):
        return []
    inq, out = False, []
    for line in r.stdout.decode("utf-8", "replace").splitlines():
        if line.startswith("queue ("):
            inq = True
        elif inq and line[:1] not in (" ", ""):
            inq = False
        elif inq:
            m = S._QUEUE_ROW.match(line)
            if m:
                out.append(int(m.group(1)))
    return out


def rand_events(rng, n):
    kinds = ["ready", "ready", "ready", "checks_failed", "conflict", "closed", "merged", "merged", "main_red", "opened",
             "revert_opened", "unknown"]
    out = []
    for i in range(n):
        k = kinds[rng.randrange(len(kinds))]
        e = {"kind": k, "pr": rng.randrange(1, 7), "t": 100 + i * rng.randrange(0, 5)}
        if k in ("merged", "revert_opened") and rng.random() < 0.35:
            e["revert_of"] = rng.randrange(1, 7)
        if k == "merged" and rng.random() < 0.05:
            e["revert_of"] = None
        if k == "main_red":
            e["pr"] = None
            e["sha"] = ["abc", "def", None, "", "?"][rng.randrange(5)]
        out.append(e)
    return out


def rand_decision(rng, t):
    a = ["queue", "claim", "release", "merge", "hold", "revert", "resume"][rng.randrange(7)]
    pr = None if a in ("claim", "release", "resume") or (a == "hold" and rng.random() < 0.3) else rng.randrange(1, 7)
    return {"t": t, "action": a, "pr": pr, "reason": ["conflict", "checks-failed", "main-red"][rng.randrange(3)],
            "pos": rng.randrange(1, 5)}


LOG_LINES = (
    "2026-12-03T10:00:00Z INFO PR #{n} merged by alee: {rest}", "2026-12-03T10:00:01Z ALERT PR #{n} closed by alee: {rest}",
    "2026-12-03T10:00:02Z INFO PR #{n} opened by bot: {rest}", "2026-12-03T10:00:03Z INFO PR #{n} conflicts with main",
    "2026-12-03T10:00:04Z ALERT check ci failure on PR #{n} (abc)", "2026-12-03T10:00:05Z ALERT workflow w timed_out on PR #{n} (x)",
    "2026-12-03T10:00:06Z ALERT check ci failure on main at {sha}: main is red",
    "2026-12-03T10:00:07Z ALERT workflow w startup_failure on main at {sha}: main is red",
    "2026-12-03T10:00:08Z INFO something else #{n}", "garbage {n}", "", "2026-12-03T10:00:09Z DEBUG PR #{n} merged by a: b")
REVERT_RESTS = ("Revert PR #{r} (main went red) (revert-{r})", "Revert PR #{r} (main went red) (alee/x)", "fix thing (b)", "")


class OracleTests(unittest.TestCase):
    """The refactored engine, comparison, parser and queue reader against the frozen copy above, on seeded inputs."""

    def test_shadow_decisions_match_on_random_event_streams(self):
        kinds_seen = set()
        for seed in range(400):
            rng = random.Random(seed)
            new, old = S.Shadow(), OldShadow()
            for e in rand_events(rng, rng.randrange(1, 40)):
                got, want = new.feed(dict(e)), old.feed(dict(e))
                self.assertEqual(got, want, (seed, e))
                kinds_seen.update(d["action"] for d in got)
                self.assertEqual((new.queue, new.merging, new.claim, new.merged, new.red, new.reverted),
                                 (old.queue, old.merging, old.claim, old.merged, old.red, old.reverted), (seed, e))
        self.assertEqual(kinds_seen, {"queue", "claim", "release", "merge", "hold", "revert", "resume"})

    def test_render_matches_for_every_action_and_a_bad_one(self):
        for seed in range(300):
            d = rand_decision(random.Random(seed), seed)
            try:
                want = old_render(d)
            except (TypeError, ValueError) as err:
                with self.assertRaises(type(err)):
                    S.render(d)
                continue
            self.assertEqual(S.render(d), want, d)
        with self.assertRaises(ValueError):
            S.render({"action": "nope", "pr": 1, "reason": None, "pos": None})

    def test_parse_watch_line_matches(self):
        results = set()
        for seed in range(500):
            rng = random.Random(seed)
            tpl = LOG_LINES[rng.randrange(len(LOG_LINES))]
            rest = REVERT_RESTS[rng.randrange(len(REVERT_RESTS))].format(r=rng.randrange(1, 9))
            line = tpl.format(n=rng.randrange(1, 99), rest=rest, sha=["abc123", "?", "", "ZZ"][rng.randrange(4)])
            got = S.parse_watch_line(line + ("\n" if rng.random() < 0.5 else ""))
            self.assertEqual(got, old_parse_watch_line(line + "\n"), line)
            results.add(got["kind"] if got else None)
        self.assertEqual(results, {None, "merged", "closed", "revert_opened", "conflict", "checks_failed", "main_red"})

    def test_compare_and_report_match_on_random_runs(self):
        for seed in range(400):
            rng = random.Random(seed)
            decisions = [rand_decision(rng, 100 + i) for i in range(rng.randrange(0, 14))]
            actual = [e for e in rand_events(rng, rng.randrange(0, 20)) if e["kind"] != "unknown"]
            got, want = S.compare(decisions, actual), old_compare(decisions, actual)
            self.assertEqual(got, want, seed)
            self.assertEqual(S.report(got), S.report(want), seed)

    def test_compare_edge_cases(self):
        merged = {"kind": "merged", "pr": 3, "t": 50, "revert_of": None}
        for decisions, actual in (
                ([], []), ([dec("merge", 3, t=60)], [merged]), ([dec("merge", 3, t=40)], [merged]),
                ([dec("merge", 3, t=40)], [{"kind": "closed", "pr": 3, "t": 41}]), ([dec("merge", 3, t=40)], []),
                ([dec("hold", 3, t=40, reason="conflict")], [merged]), ([dec("hold", 3, t=40, reason="conflict")], []),
                ([dec("revert", 3, t=40)], [{"kind": "revert_opened", "pr": 9, "t": 41, "revert_of": 3}]),
                ([dec("revert", 3, t=40)], []), ([], [{"kind": "merged", "pr": 9, "t": 41, "revert_of": 3}]),
                ([dec("merge", 3), dec("merge", 3), dec("merge", 4)],
                 [merged, {"kind": "merged", "pr": 4, "t": 10, "revert_of": None}])):
            self.assertEqual(S.compare(decisions, actual), old_compare(decisions, actual), (decisions, actual))

    def test_board_queue_matches_on_varied_boards(self):
        boards = ("", "prs:\n  #1 x\nqueue (merge:main free):\n  1. #11 waiting (ready by a 3d ago)\n  2. #12 integrating\n"
                  "  3. #13 checking more\n  4. #bad waiting\nmembers:\n  5. #14 waiting\n",
                  "queue (x):\n  1. #5 waiting\n\n  2. #6 waiting\nqueue (again):\n  1. #7 checking\n",
                  "queue (x):\nnext:\n  1. #8 waiting\n", "  1. #9 waiting\n", "queue (x):\n  1. #1234567890 waiting\n")
        with tempfile.TemporaryDirectory() as tmp:
            for i, text in enumerate(boards):
                put(os.path.join(tmp, "board.txt"), text)
                script = os.path.join(tmp, "fake.sh")
                put(script, '#!/bin/sh\ncat "$(dirname "$0")/board.txt"\n')
                os.chmod(script, os.stat(script).st_mode | stat.S_IXUSR)
                k = [script]
                self.assertEqual(S.board_queue(k, "lobby"), old_board_queue(k, "lobby"), i)
            self.assertEqual(S.board_queue(["/nonexistent/klatch"], "lobby"), old_board_queue(["/nonexistent/klatch"], "lobby"))
            self.assertEqual(S.board_queue([script], "lobby"), [])
            put(os.path.join(tmp, "board.txt"), boards[1])
            self.assertEqual(S.board_queue([script], "lobby"), [11, 12, 13])


if __name__ == "__main__":
    unittest.main()
