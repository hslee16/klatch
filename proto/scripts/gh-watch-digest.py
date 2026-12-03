"""The digest of the GitHub watcher (#1329): one webhook event to at most a few one-line notes (INFO or ALERT).
Loaded by gh-watch-receiver.py by path (`python3 -I` has no script dir on sys.path); Python 3 standard library only.

Pure: no file, no process, no connection. Every character of every payload is data: control, format, separator and
unassigned characters are removed and every field is cut (see `clean`).
"""
import collections
import unicodedata

FAIL_CONCLUSIONS = ("failure", "timed_out", "startup_failure")
FIELD_MAX = 80
LINE_MAX = 300
SEEN_MAX = 4096
_DROPPED_CATEGORIES = ("Cc", "Cf", "Zl", "Zp", "Cs", "Co", "Cn")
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

    def __init__(self):
        self.drafts = collections.OrderedDict()
        # the required check names (#1333, limit 2), cleaned as the payload's names are; None means every failed check
        # is an alert (no list configured, or a list that could not be trusted)
        self.required = None

    def is_required(self, name):
        return self.required is None or name in self.required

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


def digest(event, payload, state):
    """One event to a list of (severity, text). Never raises on a malformed payload: it returns what it can read."""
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
    return [(sev, text[:LINE_MAX]) for sev, text in out]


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
        out.append(("INFO", "PR #%d %s by %s: %s (%s)" % (n, word, who, title, branch)))
    if _pr_conflicts(action, p):
        out.append(("ALERT", "PR #%d conflicts with %s (GitHub mergeable_state dirty): %s" % (n, base, title)))
    return out


def _failed_run(event, payload, action):
    """The check_run or workflow_run object when it completed with a failing conclusion, else None."""
    obj = payload.get(event)
    if not isinstance(obj, dict) or action != "completed":
        return None
    return obj if obj.get("conclusion") in FAIL_CONCLUSIONS else None


def _run(ev):
    event, main, state = ev.name, ev.main, ev.state
    obj = _failed_run(event, ev.payload, ev.action)
    if obj is None:
        return []
    name = clean(obj.get("name"))
    what = "check" if event == "check_run" else "workflow"
    branch = get(obj, "check_suite", "head_branch") if event == "check_run" else obj.get("head_branch")
    concl = clean(obj.get("conclusion"))
    # a failed check that is not in the configured required list is context (INFO), not an alert
    sev, note = ("ALERT", "") if state.is_required(name) else ("INFO", " (not required)")
    if branch == main:
        return [(sev, "%s %s %s on %s at %s: main is red%s" % (what, name, concl, clean(main),
                                                                short(obj.get("head_sha")), note))]
    return [(sev, "%s %s %s on PR #%d (%s)%s" % (what, name, concl, n, clean(branch), note))
            for n in pr_numbers(obj.get("pull_requests")) if not state.is_draft(n)]


def _push(ev):
    payload, main = ev.payload, ev.main
    if payload.get("ref") != "refs/heads/" + main or payload.get("deleted") is True:
        return []
    commits = payload.get("commits")
    count = len(commits) if isinstance(commits, list) else 0
    return [("INFO", "%s moved to %s (%d commits, pushed by %s); open PRs may now conflict" % (
        clean(main), short(payload.get("after")), count, clean(get(payload, "pusher", "name"))))]


def _issues(ev):
    action, payload = ev.action, ev.payload
    i = payload.get("issue")
    n = get(i, "number")
    if not isinstance(n, int):
        return []
    title = clean(get(i, "title"))
    if action == "opened":
        return [("INFO", "issue #%d opened by %s: %s" % (n, clean(get(i, "user", "login")), title))]
    if action == "labeled":
        return [("INFO", "issue #%d labeled %s: %s" % (n, clean(get(payload, "label", "name")), title))]
    return []


_DIGESTERS = {"pull_request": _pull_request, "check_run": _run, "workflow_run": _run, "push": _push,
              "issues": _issues}
