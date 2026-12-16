"""The digest of the GitHub watcher (#1329): one webhook event to at most a few one-line notes (INFO or ALERT).
Loaded by gh-watch-receiver.py by path (`python3 -I` has no script dir on sys.path); Python 3 standard library only.

Pure: no file, no process, no connection. Every character of every payload is data: control, format, separator and
unassigned characters are removed and every field is cut (see `clean`).
"""
import collections
import re
import unicodedata

FAIL_CONCLUSIONS = ("failure", "timed_out", "startup_failure")
FIELD_MAX = 80
LINE_MAX = 300
SEEN_MAX = 4096
_DROPPED_CATEGORIES = ("Cc", "Cf", "Zl", "Zp", "Cs", "Co", "Cn")
# the conclusions of a finished check that satisfy a required check (GitHub counts a skipped one as passed)
PASS_CONCLUSIONS = ("success", "neutral", "skipped")
HEX_SHA = re.compile(r"[0-9a-f]{7,40}")
# a required-list check name posted as it is only when it is this plain (letters, digits, spaces, a few marks)
POSTABLE_NAME = re.compile(r"[A-Za-z0-9 ._/:()+,-]{1,80}")
GENERIC_CHECK = "a check"
# what each digester reads: the event name, the payload's action, the payload, the default branch and the State
_Event = collections.namedtuple("_Event", "name action payload main state")
# the pull request actions that are one INFO line with a fixed word ("opened" and "closed" read the payload too)
_PR_WORDS = {"reopened": "reopened", "ready_for_review": "ready for review", "synchronize": "updated (new push)"}


def clean(value, limit=FIELD_MAX):
    """Payload text as inert, single-line, bounded text: control, format, separator and unassigned characters become
    spaces, runs of white space collapse, and the result is cut at `limit` characters with `...`."""
    if isinstance(value, bool) or not isinstance(value, (str, int)):
        return ""
    text = "".join(" " if unicodedata.category(c) in _DROPPED_CATEGORIES else c for c in str(value))
    text = " ".join(text.split())
    return text if len(text) <= limit else text[: limit - 3] + "..."


def get(obj, *path):
    for key in path:
        if not isinstance(obj, dict):
            return None
        obj = obj.get(key)
    return obj


def own_head(obj, payload):
    """False when the payload says the commit comes from another repository: a check on a fork PR made from the fork's
    own `main` says nothing about our main (#1404, #2751). Compares what the payload carries (`head_repository` of a
    workflow run, the head repository of each pull request a check names, by full name or id) with the repository
    itself. A check_run that names no head repository and no pull request cannot be told apart; that is a known limit
    (PR-SWEEP.md). The one rule for the digest and the feed."""
    repo = payload.get("repository") if isinstance(payload.get("repository"), dict) else {}
    heads = [obj.get("head_repository"), get(obj, "check_suite", "head_repository")]
    items = obj.get("pull_requests")
    for item in items if isinstance(items, list) else []:
        heads.append(get(item, "head", "repo"))
    return not any(_differs(head, repo) for head in heads)


def _differs(head, repo):
    """True when `head` is a repository mapping that names a different repository than `repo`."""
    return isinstance(head, dict) and any(_field_differs(head, repo, field) for field in ("full_name", "id"))


def _field_differs(head, repo, field):
    """True when both mappings carry `field` and the values differ."""
    mine, theirs = head.get(field), repo.get(field)
    return mine is not None and theirs is not None and mine != theirs


def _pr_number(item):
    n = item.get("number") if isinstance(item, dict) else None
    return n if isinstance(n, int) and not isinstance(n, bool) else None


def pr_numbers(items):
    if not isinstance(items, list):
        return []
    return [n for n in map(_pr_number, items) if n is not None]


class State:
    """The little the digest remembers: which PR numbers were last seen as drafts (a failed check on a draft is not an
    alert). A PR never seen is treated as not a draft."""

    # the feed gets this module's rule through the State it is handed
    own_head = staticmethod(own_head)

    def __init__(self):
        self.drafts = collections.OrderedDict()
        # the required check names (#1333, limit 2), cleaned as the payload's names are; None means every failed check
        # is an alert (no list configured, or a list that could not be trusted)
        self.required = None
        # (PR number, head sha) -> {"ok": names that passed, "done": whether the green line was written} (#1337)
        self.heads = collections.OrderedDict()
        # the green lines of the event being digested: (PR number, short sha, required count); reset by every digest
        self.fired_green = []

    def is_required(self, name):
        return self.required is None or name in self.required

    def check_label(self, name):
        """The name of a check as a posted note may carry it (#1337): only a name from the required list (operator text,
        not payload text) and only a plain one; any other check is `a check`."""
        if self.required and name in self.required and POSTABLE_NAME.fullmatch(name):
            return name
        return GENERIC_CHECK

    def _head(self, number, sha):
        key = (number, sha)
        entry = self.heads.get(key)
        if entry is None:
            entry = self.heads[key] = {"ok": set(), "done": False}
            while len(self.heads) > SEEN_MAX:
                self.heads.popitem(last=False)
        self.heads.move_to_end(key)
        return entry

    def check_failed(self, number, sha, name):
        """A required check failed on this head: it no longer counts as passed."""
        if self.required and name in self.required:
            self._head(number, sha)["ok"].discard(name)

    def check_passed(self, number, sha, name):
        """A check passed on this head. True the first time every required check has passed for it (the green line)."""
        if not self.required or name not in self.required:
            return False
        entry = self._head(number, sha)
        entry["ok"].add(name)
        if entry["done"] or not self.required <= entry["ok"]:
            return False
        entry["done"] = True
        return True

    def is_green(self, number, short_sha):
        """True while every required check has passed on the head of this PR that starts with `short_sha`."""
        return bool(self.required) and any(
            n == number and sha.startswith(short_sha) and self.required <= entry["ok"]
            for (n, sha), entry in self.heads.items())

    def set_draft(self, number, draft):
        if draft:
            self.drafts[number] = True
            while len(self.drafts) > SEEN_MAX:
                self.drafts.popitem(last=False)
        else:
            self.drafts.pop(number, None)

    def is_draft(self, number):
        return number in self.drafts


def default_branch(payload):
    b = get(payload, "repository", "default_branch")
    return b if isinstance(b, str) and b else "main"


def short(sha):
    return clean(sha, 40)[:7] if isinstance(sha, str) else "?"


def sha7(sha):
    """The first seven characters of a hex sha, or None for anything else: a posted note carries no other sha text."""
    return sha[:7] if isinstance(sha, str) and HEX_SHA.fullmatch(sha) else None


def digest(event, payload, state):
    """One event to a list of (severity, text) for the log. Never raises on a malformed payload: it returns what it can
    read."""
    return [(sev, rich) for sev, rich, _ in digest_notes(event, payload, state)]


def digest_notes(event, payload, state):
    """One event to a list of (severity, text for the log, text to post). The posted text is a fixed template (#1337):
    severity, event, a PR or run number, a check name from the required list and a validated short sha, and no free
    text from the payload (title, branch, login, commit message, label). The log text keeps the cleaned payload text."""
    state.fired_green = []
    if not isinstance(payload, dict):
        return []
    try:
        return _digest(event, payload, state)
    except (KeyError, TypeError, ValueError, AttributeError):
        return []


def _digest(event, payload, state):
    action = payload.get("action")
    main = default_branch(payload)
    out = _DIGESTERS.get(event, _nothing)(_Event(event, action, payload, main, state))
    # issue_comment and ping are accepted (so the sender sees success) but produce no note: comment text is the
    # least trustworthy input and awareness of it is not part of this watcher
    return [(sev, rich[:LINE_MAX], fixed[:LINE_MAX]) for sev, rich, fixed in out]


def _nothing(ev):
    return []


def _pr_word(action, p):
    """The word for a pull request action that gets a line, or None. Never a lookup keyed by a non-string action (an
    unhashable payload value would raise and drop the conflict alert below)."""
    if action == "opened":
        return "opened (draft)" if p.get("draft") else "opened"
    if action == "closed":
        return "merged" if p.get("merged") is True else "closed"
    return _PR_WORDS.get(action) if isinstance(action, str) else None


def _outside(p, repo):
    """True when the pull request's head is not a branch of this repository: another repository, or a deleted one
    (GitHub sends a null repo). The log line says so, so nobody takes a fork's branch name for one of ours (#2910)."""
    head = p.get("head") if isinstance(p.get("head"), dict) else {}
    return "repo" in head and (head["repo"] is None or _differs(head["repo"], repo if isinstance(repo, dict) else {}))


def _pr_conflicts(action, p):
    return p.get("state") != "closed" and action != "closed" and p.get("mergeable_state") == "dirty"


def _pull_request(ev):
    action, payload, main, state = ev.action, ev.payload, ev.main, ev.state
    p = payload.get("pull_request")
    n = payload.get("number", get(p, "number"))
    if not isinstance(p, dict) or not isinstance(n, int):
        return []
    state.set_draft(n, bool(p.get("draft")) and p.get("state") != "closed")
    who = clean(get(p, "user", "login"))
    title = clean(p.get("title"))
    branch = clean(get(p, "head", "ref"))
    base = clean(get(p, "base", "ref")) or main
    out = []
    word = _pr_word(action, p)
    if word is not None:
        where = " from another repository" if _outside(p, payload.get("repository")) else ""
        out.append(("INFO", "PR #%d %s by %s: %s (%s)%s" % (n, word, who, title, branch, where),
                    "PR #%d %s" % (n, word)))
    if _pr_conflicts(action, p):
        out.append(("ALERT", "PR #%d conflicts with %s (GitHub mergeable_state dirty): %s" % (n, base, title),
                    "PR #%d conflicts with its base branch" % n))
    return out


def _completed(event, payload, action):
    """The check_run or workflow_run object of a completed run, else None."""
    obj = payload.get(event)
    return obj if isinstance(obj, dict) and action == "completed" else None


def _run(ev):
    event, main, state = ev.name, ev.main, ev.state
    obj = _completed(event, ev.payload, ev.action)
    if obj is None:
        return []
    branch = get(obj, "check_suite", "head_branch") if event == "check_run" else obj.get("head_branch")
    on_main = branch == main and own_head(obj, ev.payload)
    if obj.get("conclusion") in PASS_CONCLUSIONS:
        return [] if on_main else _greens(obj, state)
    if obj.get("conclusion") not in FAIL_CONCLUSIONS:
        return []
    name = clean(obj.get("name"))
    what = "check" if event == "check_run" else "workflow"
    concl = clean(obj.get("conclusion"))
    label = state.check_label(name)
    # a failed check that is not in the configured required list is context (INFO), not an alert
    sev, note = ("ALERT", "") if state.is_required(name) else ("INFO", " (not required)")
    if on_main:
        sha = sha7(obj.get("head_sha")) or "?"
        return [(sev, "%s %s %s on %s at %s: main is red%s" % (what, name, concl, clean(main),
                                                                short(obj.get("head_sha")), note),
                 "%s %s %s on main at %s: main is red%s" % (what, label, concl, sha, note))]
    out = []
    for n in pr_numbers(obj.get("pull_requests")):
        if HEX_SHA.fullmatch(str(obj.get("head_sha"))):
            state.check_failed(n, obj["head_sha"], name)
        if not state.is_draft(n):
            out.append((sev, "%s %s %s on PR #%d (%s)%s" % (what, name, concl, n, clean(branch), note),
                        "%s %s %s on PR #%d%s" % (what, label, concl, n, note)))
    return out


def _greens(obj, state):
    """The green line (#1337) for each PR a passing check names, when it completes the required set for the head. Needs a
    configured required list, a hex head sha and a PR that is not a draft. One INFO line per PR and head, fixed text."""
    sha, name = obj.get("head_sha"), clean(obj.get("name"))
    if not state.required or not isinstance(sha, str) or not HEX_SHA.fullmatch(sha):
        return []
    out = []
    for n in pr_numbers(obj.get("pull_requests")):
        if state.is_draft(n) or not state.check_passed(n, sha, name):
            continue
        state.fired_green.append((n, sha7(sha), len(state.required)))
        line = "required checks green on PR #%d at %s (%d required)" % (n, sha7(sha), len(state.required))
        out.append(("INFO", line, line))
    return out


def _push(ev):
    payload, main = ev.payload, ev.main
    if payload.get("ref") != "refs/heads/" + main or payload.get("deleted") is True:
        return []
    commits = payload.get("commits")
    count = len(commits) if isinstance(commits, list) else 0
    return [("INFO", "%s moved to %s (%d commits, pushed by %s); open PRs may now conflict" % (
        clean(main), short(payload.get("after")), count, clean(get(payload, "pusher", "name"))),
             "main moved to %s (%d commits); open PRs may now conflict" % (sha7(payload.get("after")) or "?", count))]


def _issues(ev):
    action, payload = ev.action, ev.payload
    i = payload.get("issue")
    n = get(i, "number")
    if not isinstance(n, int):
        return []
    title = clean(get(i, "title"))
    if action == "opened":
        return [("INFO", "issue #%d opened by %s: %s" % (n, clean(get(i, "user", "login")), title),
                 "issue #%d opened" % n)]
    if action == "labeled":
        return [("INFO", "issue #%d labeled %s: %s" % (n, clean(get(payload, "label", "name")), title),
                 "issue #%d labeled" % n)]
    return []


_DIGESTERS = {"pull_request": _pull_request, "check_run": _run, "workflow_run": _run, "push": _push,
              "issues": _issues}
