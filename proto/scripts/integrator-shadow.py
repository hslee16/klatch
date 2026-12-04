"""The integrator's DRY RUN against the real flow (#1412, epic #863, owner decision 2026-12-03).

  integrator-shadow.py run     [--room lobby] [--klatch CMD] [--watch-log FILE] [--decisions FILE]
                               [--once] [--from-start] [--print-only] [--poll S]
  integrator-shadow.py compare [--watch-log FILE] [--decisions FILE] [--since EPOCH]

`run` watches two things: the lobby's merge queue (read with `klatch board ROOM`, digits and a state word only) and the
one-line notes of the GitHub watcher in gh-watch.log (PR merged or closed, conflict, checks failed, main red), and decides
what an integrator WOULD do. Each decision is posted to the lobby as a fixed template of integers, `would: ...`, and
appended to a decisions file (JSON lines). It never claims, merges, pushes or reverts anything: the only klatch commands
it runs are `board` and `post`, and it has no network, no `gh`, no `git` and no credential. The keeper and the sweep stay
the real path and the slow backstop.

`compare` reads the decisions and the same gh-watch.log (what really happened) and reports, per PR, whether the dry run
agreed with the real merge, whether the merge order matched, and whether a red main was reverted as the dry run would have
done. That report is the evidence for the later cutover decision, which is the owner's.

Everything read is data: a log line only yields an integer, a kind, a sha and a time; a title is never kept or posted.
Python 3 standard library only.
"""
import argparse
import calendar
import json
import os
import re
import signal
import subprocess
import sys
import time

DEFAULT_ROOM = "lobby"
DEFAULT_LOG = os.path.join(os.environ.get("GH_WATCH_DIR") or os.path.join(
    os.environ.get("XDG_STATE_HOME") or os.path.join(os.path.expanduser("~"), ".local", "state"), "klatch-gh-watch"),
    "gh-watch.log")
DEFAULT_DECISIONS = os.path.join(os.path.dirname(DEFAULT_LOG), "integrator-shadow.jsonl")
SAFE_NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$")

# ---------------------------------------------------------------------------------------------------------------------
# the decision engine: events in, decisions out. Pure.
# ---------------------------------------------------------------------------------------------------------------------


def decision(action, pr=None, reason=None, t=0, pos=None):
    return {"t": t, "action": action, "pr": pr, "reason": reason, "pos": pos}


def render(d):
    """The one line posted for a decision: a fixed template made of integers and a word from a fixed list."""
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


class Shadow:
    """What an integrator would do, one event at a time. One merge at a time, in ready order, none while main is red."""

    def __init__(self, require_green=False):
        # with require_green a queued PR merges only after the watcher's green line for it (#1337); without it the
        # `ready:` word stands in for green, as before
        self.require_green = require_green
        self.green = set()
        self.queue = []
        self.merging = None
        self.claim = False
        self.merged = []
        self.red = None
        self.reverted = set()
        self.out = []
        self.now = 0

    def _say(self, action, pr=None, reason=None, pos=None):
        d = decision(action, pr, reason, self.now, pos)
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
        ready = [n for n in self.queue if n in self.green] if self.require_green else self.queue
        if not ready:
            return
        if not self.claim:
            self.claim = True
            self._say("claim")
        self.merging = ready[0]
        self.queue.remove(self.merging)
        self._say("merge", self.merging)

    def _hold(self, n, reason):
        if n in self.queue:
            self.queue.remove(n)
            self._say("hold", n, reason)
            self._pump()
            return True
        return False

    def _green(self, e):
        self.green.add(e["pr"])
        self._pump()

    def _updated(self, e):
        self.green.discard(e["pr"])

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


# ---------------------------------------------------------------------------------------------------------------------
# gh-watch.log: what the watcher saw. Only integers, a kind, a sha and a time are kept.
# ---------------------------------------------------------------------------------------------------------------------
_LINE = re.compile(r"^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)Z (?:INFO|ALERT) (.*)$")
_PR_WORD = re.compile(r"^PR #(\d{1,9}) (merged|opened|closed) by [^:]*: (.*)$")
_REVERT = re.compile(r"^Revert PR #(\d{1,9}) \(main went red\)")
_CONFLICT = re.compile(r"^PR #(\d{1,9}) conflicts with ")
_PR_RED = re.compile(r"^(?:check|workflow) .+ (?:failure|timed_out|startup_failure) on PR #(\d{1,9}) \(\S*\)$")
_GREEN = re.compile(r"^required checks green on PR #(\d{1,9}) at ([0-9a-f]{7}) \(\d{1,4} required\)$")
_UPDATED = re.compile(r"^PR #(\d{1,9}) updated \(new push\) by ")
_MAIN_RED =re.compile(r"^(?:check|workflow) .+ (?:failure|timed_out|startup_failure) on \S+ at ([0-9a-f?]{1,40}): main is red$")


def _epoch(m):
    y, mo, d, h, mi, s = (int(x) for x in m.groups()[:6])
    return calendar.timegm((y, mo, d, h, mi, s))


def _pr_event(m, t):
    n, word, rest = int(m.group(1)), m.group(2), m.group(3)
    rev = _REVERT.match(rest)
    reverted = int(rev.group(1)) if rev else None
    if word == "opened":
        return {"kind": "revert_opened", "pr": n, "t": t, "revert_of": reverted} if rev else None
    return {"kind": word, "pr": n, "t": t, "revert_of": reverted}


def parse_watch_line(line):
    """One gh-watch.log line to an event dict, or None for a line that says nothing the dry run needs."""
    m = _LINE.match(line.rstrip("\n"))
    if not m:
        return None
    t, text = _epoch(m), m.group(7)
    for rx, build in ((_PR_WORD, _pr_event),):
        found = rx.match(text)
        if found:
            return build(found, t)
    found = _GREEN.match(text)
    if found:
        return {"kind": "green", "pr": int(found.group(1)), "sha": found.group(2), "t": t}
    found = _UPDATED.match(text)
    if found:
        return {"kind": "updated", "pr": int(found.group(1)), "t": t}
    found = _CONFLICT.match(text)
    if found:
        return {"kind": "conflict", "pr": int(found.group(1)), "t": t}
    found = _PR_RED.match(text)
    if found:
        return {"kind": "checks_failed", "pr": int(found.group(1)), "t": t}
    found = _MAIN_RED.match(text)
    if found:
        return {"kind": "main_red", "pr": None, "sha": found.group(1), "t": t}
    return None


def read_log(path):
    try:
        with open(path, "rb") as f:
            text = f.read().decode("utf-8", "replace")
    except OSError:
        return []
    return [e for e in map(parse_watch_line, text.splitlines()) if e]


# ---------------------------------------------------------------------------------------------------------------------
# the comparison
# ---------------------------------------------------------------------------------------------------------------------


def _last(decisions, pr):
    mine = [d for d in decisions if d["pr"] == pr and d["action"] in ("merge", "hold")]
    return mine[-1] if mine else None


def _pr_row(pr, decisions, merged_at, closed):
    last = _last(decisions, pr)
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


def compare(decisions, actual):
    """Decisions (dicts with action, pr, t, reason) against what happened (events from the watcher log)."""
    merged_at = {e["pr"]: e["t"] for e in actual if e["kind"] == "merged" and e.get("revert_of") is None}
    closed = {e["pr"] for e in actual if e["kind"] == "closed" and e["pr"] not in merged_at}
    decided = {d["pr"] for d in decisions if d["pr"] is not None and d["action"] in ("merge", "hold")}
    rows, tally = [], {"agree": 0, "disagree": 0, "pending": 0}
    for pr in sorted(decided | set(merged_at)):
        verdict, text = _pr_row(pr, decisions, merged_at, closed)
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


def report(r):
    out = ["integrator dry run: the decisions against what really happened"]
    for pr, verdict, text in r["rows"]:
        out.append("  #%d: %s: %s" % (pr, verdict, text))
    if r["order_n"] >= 2:
        out.append("  merge order %s" % ("matches" if r["order_same"] else "differs from the dry run's"))
    if r["pending"]:
        out.append("  %d decided and not merged yet (not counted)" % r["pending"])
    total = r["agree"] + r["disagree"]
    if total == 0:
        out.append("agreement: no comparable decisions yet")
    else:
        out.append("agreement: %d of %d (%d%%)" % (r["agree"], total, round(100 * r["agree"] / total)))
    return "\n".join(out)


# ---------------------------------------------------------------------------------------------------------------------
# the command line
# ---------------------------------------------------------------------------------------------------------------------
_QUEUE_ROW = re.compile(r"^ +\d+\. #(\d{1,9}) (waiting|integrating|checking)( .*)?$")


def board_queue(klatch, room):
    """PR numbers in the board's queue section, in order; digits and a state word only. [] when it cannot be read."""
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
            m = _QUEUE_ROW.match(line)
            if m:
                out.append(int(m.group(1)))
    return out


def post(klatch, room, line):
    try:
        r = subprocess.run(klatch + ["post", room, line], capture_output=True, timeout=30, check=False,
                           stdin=subprocess.DEVNULL)
        return r.returncode == 0
    except (OSError, subprocess.SubprocessError):
        return False


class Runner:
    def __init__(self, a):
        self.a = a
        self.klatch = a.klatch.split()
        self.shadow = Shadow(require_green=a.require_green)
        self.prev_board = set()
        self.offset = 0
        if not a.from_start:
            try:
                self.offset = os.path.getsize(a.watch_log)
            except OSError:
                self.offset = 0
        self.decisions = open(a.decisions, "a", buffering=1)

    def emit(self, decisions):
        for d in decisions:
            line = render(d)
            self.decisions.write(json.dumps(d, sort_keys=True) + "\n")
            print(line, flush=True)
            if not self.a.print_only and not post(self.klatch, self.a.room, line):
                sys.stderr.write("integrator-shadow: post failed (klatch refused or could not run); decision kept\n")

    def board_events(self):
        now = int(time.time())
        cur = board_queue(self.klatch, self.a.room)
        new = [n for n in cur if n not in self.prev_board]
        self.prev_board = set(cur)
        return [{"kind": "ready", "pr": n, "t": now} for n in new]

    def log_events(self):
        try:
            size = os.path.getsize(self.a.watch_log)
            if size < self.offset:
                self.offset = 0
            with open(self.a.watch_log, "rb") as f:
                f.seek(self.offset)
                data = f.read()
        except OSError:
            return []
        end = data.rfind(b"\n") + 1
        self.offset += end
        return [e for e in map(parse_watch_line, data[:end].decode("utf-8", "replace").splitlines()) if e]

    def step(self):
        for e in self.board_events() + self.log_events():
            self.emit(self.shadow.feed(e))


def cmd_run(a):
    if not SAFE_NAME.match(a.room):
        sys.stderr.write("integrator-shadow: --room must be a plain name\n")
        return 2
    run = Runner(a)
    stop = []
    for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, lambda *_: stop.append(1))
    try:
        run.step()
        while not a.once and not stop:
            time.sleep(a.poll)
            run.step()
    finally:
        run.decisions.close()
    return 0


def cmd_compare(a):
    try:
        with open(a.decisions) as f:
            decisions = [json.loads(x) for x in f if x.strip()]
    except OSError:
        decisions = []
    except ValueError:
        sys.stderr.write("integrator-shadow: the decisions file is not JSON lines\n")
        return 2
    start = a.since if a.since is not None else min([d["t"] for d in decisions], default=0)
    actual = [e for e in read_log(a.watch_log) if e["t"] >= start]
    print(report(compare(decisions, actual)))
    return 0


def build_parser():
    ap = argparse.ArgumentParser(prog="integrator-shadow.py", description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("run", "compare"):
        p = sub.add_parser(name)
        p.add_argument("--watch-log", default=DEFAULT_LOG)
        p.add_argument("--decisions", default=DEFAULT_DECISIONS)
    r = sub.choices["run"]
    r.add_argument("--room", default=DEFAULT_ROOM)
    r.add_argument("--klatch", default=os.environ.get("INTEGRATOR_KLATCH", "klatch"))
    r.add_argument("--once", action="store_true", help="one pass, then exit")
    r.add_argument("--from-start", action="store_true", help="read the whole watcher log, not only new lines")
    r.add_argument("--print-only", action="store_true", help="print the decisions, post nothing")
    r.add_argument("--require-green", action="store_true", help="merge a queued PR only after the watcher's "
                   "`required checks green` line for it (needs a required-checks list in the receiver, #1333)")
    r.add_argument("--poll",type=float, default=5.0, help="seconds between passes")
    sub.choices["compare"].add_argument("--since", type=int, default=None, help="ignore real events before this epoch")
    return ap


def main(argv):
    a = build_parser().parse_args(argv)
    return cmd_run(a) if a.cmd == "run" else cmd_compare(a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
