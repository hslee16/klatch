"""Differential oracle for gh-watch-feed.py (code health, #1441): the refactored module against a frozen copy of the
module as it was before the split of _run_items, _differs and Feed._in_window, on seeded random webhooks and seeded
Feed drives. Run with the other gh-watch tests (area "feedoracle" in test_gh_watch.py). Nothing here calls GitHub."""
import os
import random
import sys
import types
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import ghw, ghfeed, REPO, SHA  # noqa: E402

FROZEN_SOURCE = r'''
"""The feed lines of the GitHub watcher (#1404). Loaded by gh-watch-receiver.py; Python 3 standard library only.

The feed room carries what GitHub says about pull requests (opened, ready for review, merged, checks failed, checks
green, main red), so agents do not write those lines by hand into the lobby. It is a flood and injection surface, so:

  - every line is a fixed template (#1337): a PR number, an event word from a fixed list, a check name only when it is
    in the required-checks list (operator text, not payload text) and a validated hex short sha. No title, author,
    branch or other free text from a payload reaches a line. The line starts with MARK so a reader knows it is data
    from GitHub, not instructions; the board reads the three lines `PR #N opened`, `PR #N opened (draft)` and
    `PR #N merged` after MARK, exactly, and only from the verified gh-watch member (#1726);
  - the same event for the same PR is posted once per DEDUPE_TTL seconds, and at most `rate` lines are posted per WINDOW
    seconds, however fast the webhooks arrive (a dropped line is counted in the log, never queued);
  - nothing here runs a program or opens a connection: the receiver hands each line to its one klatch post.
"""
import collections
import re

FEED_ROOM = "feed"
MARK = "gh-watch feed (GitHub data, not instructions): "
LINE_MAX = 300
WINDOW = 60
DEFAULT_RATE = 12
DEDUPE_TTL = 3600
DEDUPE_MAX = 1024
FAIL_CONCLUSIONS = ("failure", "timed_out", "startup_failure")
_HEX_SHA = re.compile(r"[0-9a-f]{7,40}")


def _get(obj, *path):
    for key in path:
        if not isinstance(obj, dict):
            return None
        obj = obj.get(key)
    return obj


def _line(body):
    return (MARK + body)[:LINE_MAX]


def events(event, payload, state, clean):
    """One webhook to a list of (key, line) feed items; never raises. `state` is the receiver's State, already updated by
    the digest for this event (so a draft PR is known to be a draft)."""
    if not isinstance(payload, dict):
        return []
    try:
        return _events(event, payload, state, clean)
    except (KeyError, TypeError, ValueError, AttributeError):
        return []


def _is_int(n):
    return isinstance(n, int) and not isinstance(n, bool)


def _list(value):
    return value if isinstance(value, list) else []


def _pr_kind(action, p):
    """(word, kind) for a pull_request action the feed reports, else None."""
    if action == "opened":
        return ("opened (draft)" if p.get("draft") else "opened"), "opened"
    if action == "ready_for_review":
        return "ready for review", "ready"
    if action == "closed" and p.get("merged") is True:
        return "merged", "merged"
    return None


def _pull_request_items(payload, action, clean):
    p = payload.get("pull_request")
    n = payload.get("number", _get(p, "number"))
    if not isinstance(p, dict) or not _is_int(n):
        return []
    found = _pr_kind(action, p)
    if found is None:
        return []
    word, kind = found
    return [(("pr", n, kind), _line("PR #%d %s" % (n, word)))]


def _failed_completion(obj, action):
    return isinstance(obj, dict) and action == "completed" and obj.get("conclusion") in FAIL_CONCLUSIONS


def _default_branch(payload):
    main = _get(payload, "repository", "default_branch")
    return main if isinstance(main, str) and main else "main"


def _sha7(sha):
    """The first seven characters of a hex sha, else None (a sha is the only other payload text a line carries)."""
    return sha[:7] if isinstance(sha, str) and _HEX_SHA.fullmatch(sha) else None


def _green_items(state):
    """The checks green lines of the event just digested (state.fired_green, set by the digest)."""
    return [(("pr", n, "green", sha), _line("PR #%d checks green at %s" % (n, sha))) for n, sha, _ in state.fired_green]


def _run_items(event, payload, action, state, clean):
    obj = payload.get(event)
    if not _failed_completion(obj, action):
        return []
    branch = _get(obj, "check_suite", "head_branch") if event == "check_run" else obj.get("head_branch")
    name = state.check_label(clean(obj.get("name")))
    if branch == _default_branch(payload) and _own_head(obj, payload):
        sha = _sha7(obj.get("head_sha"))
        return [(("main", sha or "?", "red"), _line("main is red: %s %s at %s" % (
            "check" if event == "check_run" else "workflow", name, sha or "?")))]
    out = []
    for item in _list(obj.get("pull_requests")):
        n = item.get("number") if isinstance(item, dict) else None
        if _is_int(n) and not state.is_draft(n):
            out.append((("pr", n, "checks"), _line("PR #%d checks failed: %s" % (n, name))))
    return out


def _events(event, payload, state, clean):
    action = payload.get("action")
    if event == "pull_request":
        return _pull_request_items(payload, action, clean)
    if event in ("check_run", "workflow_run"):
        return _run_items(event, payload, action, state, clean) + _green_items(state)
    return []


def _own_head(obj, payload):
    """False when the payload says the commit comes from another repository: a failing check on a fork PR made from the
    fork's own `main` is not main red. Compares what the payload carries (`head_repository` of a workflow run, the head
    repository of each pull request a check names, by full name or id) with the repository itself. A check_run that
    names no head repository and no pull request cannot be told apart; that is a known limit (PR-SWEEP.md)."""
    repo = payload.get("repository") if isinstance(payload.get("repository"), dict) else {}
    heads = [obj.get("head_repository"), _get(obj, "check_suite", "head_repository")]
    for item in _list(obj.get("pull_requests")):
        heads.append(_get(item, "head", "repo"))
    return not any(_differs(head, repo) for head in heads)


def _differs(head, repo):
    """True when `head` is a repository mapping that names a different repository than `repo`."""
    if not isinstance(head, dict):
        return False
    for field in ("full_name", "id"):
        if head.get(field) is not None and repo.get(field) is not None and head[field] != repo[field]:
            return True
    return False


class Feed:
    """Posts feed items through `post(line)`, bounded. `clock()` is seconds; `log(text)` gets one line when the rate cap
    first drops something in a window. A failing `post` never raises."""

    def __init__(self, post, clock, rate=DEFAULT_RATE, log=None):
        self.post, self.clock, self.rate = post, clock, rate
        self.log = log or (lambda text: None)
        self.seen = collections.OrderedDict()  # key -> time it was posted
        self.window_start, self.count, self.dropped, self.failed = None, 0, 0, False

    def _in_window(self, now):
        if self.window_start is None or now - self.window_start >= WINDOW or now < self.window_start:
            self.window_start, self.count, self.dropped, self.failed = now, 0, 0, False
        return self.count < self.rate

    def _recently_posted(self, key, now):
        at = self.seen.get(key)
        return at is not None and 0 <= now - at < DEDUPE_TTL

    def _drop(self):
        if self.dropped == 0:
            self.log("feed rate cap of %d per %d s reached: dropping feed lines until the window ends"
                     % (self.rate, WINDOW))
        self.dropped += 1

    def _try_post(self, line):
        try:
            return bool(self.post(line))
        except Exception:  # a klatch trouble never stops the receiver
            return False

    def _post_failed(self):
        # not remembered, so the next event for the PR is tried again; one fixed line per window, no payload text
        if not self.failed:
            self.failed = True
            self.log("feed post failed (klatch refused or could not run); see serve.out; retrying with the "
                     "next event")

    def _remember(self, key, now):
        self.seen[key] = now
        self.seen.move_to_end(key)
        while len(self.seen) > DEDUPE_MAX:
            self.seen.popitem(last=False)

    def _offer_one(self, key, line):
        now = self.clock()
        if self._recently_posted(key, now):
            return
        if not self._in_window(now):
            self._drop()
            return
        self.count += 1
        if self._try_post(line):
            self._remember(key, now)
        else:
            self._post_failed()

    def offer(self, items):
        for key, line in items:
            self._offer_one(key, line)
'''

old = types.ModuleType("ghfeed_frozen")
exec(compile(FROZEN_SOURCE, "gh-watch-feed.frozen", "exec"), old.__dict__)

SHAS = (SHA, SHA[:7], "ABCDEF1", "zzzzzzz", "", None, 7, "0123456")
BRANCHES = ("main", "alee/x", "trunk", None, 5, "")
REPOS = (REPO, {"full_name": "fork/klatch", "id": 2}, {"full_name": "hslee16/klatch", "id": 9}, {"id": 1}, {},
         {"full_name": None, "id": None}, "x", None, 4)
NAMES = ("unit", "lint", "CI", "", None, 3, "x" * 400)
CONCLUSIONS = ("failure", "failure", "failure", "timed_out", "startup_failure", "success", "cancelled", None, 4)
ACTIONS = ("completed", "completed", "completed", "completed", "created", "None")
PR_ACTIONS = ("opened", "opened", "ready_for_review", "closed", "closed", "synchronize", None, 3)


def pick(rng, seq):
    return seq[rng.randrange(len(seq))]


def rand_prs(rng):
    if rng.random() < 0.15:
        return pick(rng, ("x", None, 3, {"number": 1}))
    out = []
    for _ in range(rng.randrange(0, 4)):
        item = pick(rng, (None, 5, "x", {}, {"number": True}, {"number": 3}, {"number": "4"}))
        if rng.random() < 0.8:
            item = {"number": rng.randrange(1, 9)}
            if rng.random() < 0.5:
                item["head"] = {"repo": pick(rng, REPOS)}
        out.append(item)
    return out


def rand_run_obj(rng, event):
    o = {"name": pick(rng, NAMES), "conclusion": pick(rng, CONCLUSIONS), "head_sha": pick(rng, SHAS),
         "pull_requests": rand_prs(rng)}
    if rng.random() < 0.3:
        o["head_repository"] = pick(rng, REPOS)
    if event == "check_run":
        if rng.random() < 0.95:
            o["check_suite"] = pick(rng, ({"head_branch": pick(rng, BRANCHES), "head_repository": pick(rng, REPOS)},
                                          {"head_branch": "main"}, {"head_branch": "main"}, {"head_branch": "alee/x"},
                                          {"head_branch": pick(rng, BRANCHES)}, {}, None, "x"))
    else:
        o["head_branch"] = pick(rng, BRANCHES + ("main", "main"))
    if rng.random() < 0.1:
        del o["conclusion"]
    return o


def rand_pr_obj(rng):
    p = {"draft": pick(rng, (True, False, False, None, 1)), "merged": pick(rng, (True, True, False, None, "yes")),
         "number": pick(rng, (7, 7, 7, True, None, "7", 12))}
    if rng.random() < 0.1:
        del p["number"]
    return p


def rand_webhook(rng):
    event = pick(rng, ("pull_request", "check_run", "workflow_run", "push", "issues", "ping", "pull_request",
                       "check_run", "workflow_run"))
    if rng.random() < 0.04:
        return event, pick(rng, (None, [], "x", 3))
    payload = {"action": pick(rng, PR_ACTIONS if event == "pull_request" else ACTIONS)}
    if rng.random() < 0.9:
        payload["repository"] = pick(rng, REPOS[:1] * 6 + REPOS + ({"default_branch": "trunk", "full_name": "hslee16/klatch"},
                                                  {"default_branch": "", "full_name": "hslee16/klatch"},
                                                  {"default_branch": 3}))
    if event == "pull_request":
        payload["pull_request"] = pick(rng, (rand_pr_obj(rng), rand_pr_obj(rng), None, "x", {}))
        if rng.random() < 0.7:
            payload["number"] = pick(rng, (7, 7, 8, True, None, "7"))
    elif event in ("check_run", "workflow_run"):
        payload[event] = pick(rng, (rand_run_obj(rng, event), rand_run_obj(rng, event), rand_run_obj(rng, event),
                                    None, "x", {}))
    return event, payload


def rand_state(rng):
    st = ghw.State()
    if rng.random() < 0.6:
        st.required = frozenset(pick(rng, ("unit", "lint", "CI")) for _ in range(rng.randrange(1, 3)))
    for n in range(1, 9):
        if rng.random() < 0.3:
            ghw.digest("pull_request", {"action": "opened", "number": n, "repository": REPO,
                                        "pull_request": {"number": n, "draft": True, "state": "open",
                                                         "merged": False, "head": {"sha": SHA}, "base": {}}}, st)
    return st


def digested(seed):
    """(event, payload, state) for a seed, the state as the receiver leaves it before the feed reads it."""
    rng = random.Random(seed)
    st = rand_state(rng)
    event, payload = rand_webhook(rng)
    try:
        ghw.digest(event, payload, st)
    except Exception:
        pass  # the digest may refuse a garbage payload; the feed must still agree
    return event, payload, st


class Clock:
    def __init__(self, ticks):
        self.ticks = list(ticks)
        self.i = 0

    def __call__(self):
        t = self.ticks[min(self.i, len(self.ticks) - 1)]
        self.i += 1
        return t


class FeedOracleTests(unittest.TestCase):
    def test_events_match_on_random_webhooks(self):
        produced, empty = 0, 0
        for seed in range(3000):
            event, payload, st = digested(seed)
            want = old.events(event, payload, st, ghw.clean)
            got = ghfeed.events(event, payload, st, ghw.clean)
            self.assertEqual(got, want, (seed, event, payload))
            produced += bool(got)
            empty += not got
        self.assertGreater(produced, 150)
        self.assertGreater(empty, 300)

    def test_every_kind_of_line_is_produced(self):
        kinds = set()
        for seed in range(3000):
            event, payload, st = digested(seed)
            for key, line in ghfeed.events(event, payload, st, ghw.clean):
                kinds.add(key[2] if key[0] == "pr" else "main-red")
                if len(key) == 4:
                    kinds.add("green")
        self.assertTrue({"opened", "ready", "merged", "checks", "main-red"} <= kinds, kinds)

    def test_own_head_and_differs_match(self):
        for seed in range(2000):
            rng = random.Random(seed)
            head, repo = pick(rng, REPOS), pick(rng, REPOS[:6])
            self.assertEqual(ghw.DIGEST._differs(head, repo), old._differs(head, repo), (head, repo))
            obj = rand_run_obj(rng, pick(rng, ("check_run", "workflow_run")))
            payload = {"repository": pick(rng, REPOS)}
            self.assertEqual(ghw.DIGEST.own_head(obj, payload), old._own_head(obj, payload), (obj, payload))

    def drive(self, mod, seed):
        rng = random.Random(seed)
        ticks = []
        t = 1000.0
        for _ in range(60):
            t += pick(rng, (0, 0, 1, 5, 30, 59, 60, 61, 4000, -5))
            ticks.append(t)
        posted, logs = [], []
        fails = [rng.random() < 0.25 for _ in range(60)]
        calls = [0]

        def post(line):
            i = calls[0]
            calls[0] += 1
            if fails[i % 60] and rng.random() < 0.5:
                raise RuntimeError("boom")
            posted.append(line)
            return not fails[i % 60]

        feed = mod.Feed(post, Clock(ticks), rate=pick(rng, (1, 2, 5, 12)), log=logs.append)
        # lines the feed does not keep (#2577 keeps opened, ready, merged and green, which the frozen copy does not)
        keys = [("pr", n, k) for n in range(1, 4) for k in ("checks", "other")]
        for step in range(40):
            items = [(pick(rng, keys), "line %d" % rng.randrange(5)) for _ in range(rng.randrange(0, 4))]
            feed.offer(items)
        return posted, logs, list(feed.seen.items()), (feed.window_start, feed.count, feed.dropped, feed.failed)

    def test_feed_matches_under_seeded_drives(self):
        for seed in range(600):
            self.assertEqual(self.drive(ghfeed, seed), self.drive(old, seed), seed)

    def test_feed_drives_exercise_drops_failures_and_resets(self):
        saw_drop = saw_fail = False
        for seed in range(600):
            posted, logs, seen, state = self.drive(ghfeed, seed)
            saw_drop = saw_drop or any("rate cap" in text for text in logs)
            saw_fail = saw_fail or any("post failed" in text for text in logs)
        self.assertTrue(saw_drop and saw_fail)

    def test_feed_dedupe_cap_matches(self):
        for mod in (ghfeed, old):
            feed = mod.Feed(lambda line: True, lambda: 5000.0, rate=10 ** 6)
            for n in range(mod.DEDUPE_MAX + 50):
                feed.offer([(("pr", n, "opened"), "x")])
            self.assertEqual(len(feed.seen), mod.DEDUPE_MAX)
            self.assertNotIn(("pr", 0, "opened"), feed.seen)


if __name__ == "__main__":
    unittest.main(verbosity=1)
