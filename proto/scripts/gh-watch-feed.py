"""The feed lines of the GitHub watcher (#1404). Loaded by gh-watch-receiver.py; Python 3 standard library only.

The feed room carries what GitHub says about pull requests (opened, ready for review, merged, checks failed, checks
green, main red), so agents do not write those lines by hand into the lobby. It is a flood and injection surface, so:

  - every line is a fixed template (#1337): a PR number, an event word from a fixed list, a check name only when it is
    in the required-checks list (operator text, not payload text) and a validated hex short sha. No title, author,
    branch or other free text from a payload reaches a line. The line starts with MARK so a reader knows it is data
    from GitHub, not instructions; the board reads the three lines `PR #N opened`, `PR #N opened (draft)` and
    `PR #N merged` after MARK, exactly, and only from the verified gh-watch member (#1726);
  - the same event for the same PR is posted once per DEDUPE_TTL seconds, and at most `rate` lines are posted per WINDOW
    seconds, however fast the webhooks arrive (a dropped line is counted in the log);
  - a failed or dropped line is not queued, with one exception: the opened, ready for review, merged and checks green
    lines each come from one webhook (green once per PR and head), so the feed keeps them (at most PENDING_MAX, in
    memory) and offers them again with later events (#2542, #2577); a kept opened or ready line is dropped when the
    merged line of the same PR is offered or already posted, so a late line never folds a merged PR back to open;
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
PENDING_MAX = 32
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


def _head_branch(event, obj):
    return _get(obj, "check_suite", "head_branch") if event == "check_run" else obj.get("head_branch")


def _main_red_items(event, obj, name):
    sha = _sha7(obj.get("head_sha"))
    return [(("main", sha or "?", "red"), _line("main is red: %s %s at %s" % (
        "check" if event == "check_run" else "workflow", name, sha or "?")))]


def _pr_check_items(obj, state, name):
    out = []
    for item in _list(obj.get("pull_requests")):
        n = item.get("number") if isinstance(item, dict) else None
        if _is_int(n) and not state.is_draft(n):
            out.append((("pr", n, "checks"), _line("PR #%d checks failed: %s" % (n, name))))
    return out


def _run_items(event, payload, state, clean):
    """The failure lines of a check_run or workflow_run that completed failed: main red when it ran on the default
    branch of this repository, else one line per non-draft PR it names."""
    obj = payload.get(event)
    if not _failed_completion(obj, payload.get("action")):
        return []
    name = state.check_label(clean(obj.get("name")))
    if _head_branch(event, obj) == _default_branch(payload) and _own_head(obj, payload):
        return _main_red_items(event, obj, name)
    return _pr_check_items(obj, state, name)


def _events(event, payload, state, clean):
    if event == "pull_request":
        return _pull_request_items(payload, payload.get("action"), clean)
    if event in ("check_run", "workflow_run"):
        return _run_items(event, payload, state, clean) + _green_items(state)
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
    return isinstance(head, dict) and any(_field_differs(head, repo, field) for field in ("full_name", "id"))


def _field_differs(head, repo, field):
    """True when both mappings carry `field` and the values differ."""
    mine, theirs = head.get(field), repo.get(field)
    return mine is not None and theirs is not None and mine != theirs


def _is_kept(key):
    """Keys of lines that one webhook produces once and no later event repeats: opened, ready, merged, checks green."""
    return key[:1] == ("pr",) and (key[2:3] in (("opened",), ("ready",), ("merged",)) and len(key) == 3
                                   or key[2:3] == ("green",) and len(key) == 4)


def _stale(key, known):
    """An opened or ready line must not follow the merged line of the same PR (the board would fold it back to open)."""
    return key[:1] == ("pr",) and key[2:3] in (("opened",), ("ready",)) and ("pr", key[1], "merged") in known


class Feed:
    """Posts feed items through `post(line)`, bounded. `clock()` is seconds; `log(text)` gets one line when the rate cap
    first drops something in a window. A failing `post` never raises."""

    def __init__(self, post, clock, rate=DEFAULT_RATE, log=None):
        self.post, self.clock, self.rate = post, clock, rate
        self.log = log or (lambda text: None)
        self.seen = collections.OrderedDict()  # key -> time it was posted
        self.window_start, self.count, self.dropped, self.failed = None, 0, 0, False
        self.pending = collections.OrderedDict()  # key -> checks green line not posted yet (#2542)

    def _window_over(self, now):
        return now - self.window_start >= WINDOW or now < self.window_start

    def _in_window(self, now):
        if self.window_start is None or self._window_over(now):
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
        # not remembered as posted, so it can be offered again; one fixed line per window, no payload text
        if not self.failed:
            self.failed = True
            self.log("feed post failed (klatch refused or could not run); see serve.out; retrying with the "
                     "next event")

    def _remember(self, key, now):
        self.seen[key] = now
        self.seen.move_to_end(key)
        while len(self.seen) > DEDUPE_MAX:
            self.seen.popitem(last=False)

    def _keep(self, key, line):
        """Hold a line that was not posted, if no later event would produce it again."""
        if not _is_kept(key):
            return
        self.pending[key] = line
        while len(self.pending) > PENDING_MAX:
            self.pending.popitem(last=False)

    def _send(self, key, line, now):
        """One post inside the window; True when it worked."""
        self.count += 1
        if self._try_post(line):
            self._remember(key, now)
            self.pending.pop(key, None)
            return True
        self._post_failed()
        return False

    def _forget_before_merged(self, key):
        if key[:1] == ("pr",) and key[2:3] == ("merged",):
            for kind in ("opened", "ready"):
                self.pending.pop(("pr", key[1], kind), None)

    def _offer_one(self, key, line):
        now = self.clock()
        self._forget_before_merged(key)
        if _stale(key, self.seen) or _stale(key, self.pending):
            return
        if self._recently_posted(key, now):
            return
        if not self._in_window(now):
            self._drop()
            self._keep(key, line)
            return
        if not self._send(key, line, now):
            self._keep(key, line)

    def _retry(self, keys, holds):
        """Offer kept lines again, oldest first, within the rate cap. It stops at the first failure (a klatch that hangs
        costs one try per event) and sends that line to the back so it does not block the others."""
        for key in keys:
            line = self.pending.get(key)
            if line is None or not holds(key) or _stale(key, self.seen):
                continue
            now = self.clock()
            if not self._in_window(now):
                return
            if not self._send(key, line, now):
                self.pending.move_to_end(key)
                return

    def offer(self, items, holds=lambda key: True):
        """Post the items of one event, then the lines kept from earlier events for which `holds(key)` is true now."""
        kept = list(self.pending)
        for key, line in items:
            self._offer_one(key, line)
        self._retry(kept, holds)
