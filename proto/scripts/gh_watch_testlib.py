"""Shared fixtures for the gh-watch tests (#1329, split by area in #1730).

Loads gh-watch-receiver.py as `ghw` and gh-watch-feed.py as `ghfeed` once, and holds the hand-written webhook
payload builders. Holds no TestCase, so importing it adds no tests.

The fixtures are written by hand from GitHub's documented webhook payload shapes (only the fields the digest reads).
Nothing here calls GitHub, creates a webhook or runs `gh`: the receiver runs in a subprocess on an ephemeral port and
is driven with urllib. Every receiver started is killed with SIGKILL in tearDown."""

import importlib.util
import os
import subprocess

HERE = os.path.dirname(os.path.abspath(__file__))
RECEIVER = os.path.join(HERE, "gh-watch-receiver.py")
LAUNCHER = os.path.join(HERE, "gh-watch")
SECRET = b"test-secret-not-a-credential"
ORPHAN_GUARD = os.path.join(HERE, "..", "klatch", "tests", "common", "orphan-guard.sh")
_guards = []


def guard(pid):
    """Kill -9 `pid` (a negative one is a process group) if this process goes away, even by kill -9 (#2939)."""
    _guards.append(subprocess.Popen(["/bin/sh", ORPHAN_GUARD, str(os.getpid()), str(pid), "600"],
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                    start_new_session=True))

spec = importlib.util.spec_from_file_location("ghw", RECEIVER)
ghw = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ghw)

FEED = os.path.join(HERE, "gh-watch-feed.py")
feed_spec = importlib.util.spec_from_file_location("ghfeed", FEED)
ghfeed = importlib.util.module_from_spec(feed_spec)
if os.path.exists(FEED):
    feed_spec.loader.exec_module(ghfeed)

REPO = {"full_name": "hslee16/klatch", "default_branch": "main"}
SHA = "0123456789abcdef0123456789abcdef01234567"


def pr(number=7, action="opened", **kw):
    p = {"number": number, "title": "Add the watcher", "draft": False, "state": "open", "merged": False,
         "mergeable_state": "clean", "user": {"login": "alice"}, "head": {"ref": "alee/1329-gh-watch", "sha": SHA},
         "base": {"ref": "main"}}
    p.update(kw)
    return {"action": action, "number": number, "pull_request": p, "repository": REPO}


def check_run(conclusion="failure", branch="main", prs=(), name="test"):
    return {"action": "completed", "repository": REPO,
            "check_run": {"name": name, "status": "completed", "conclusion": conclusion, "head_sha": SHA,
                          "check_suite": {"head_branch": branch},
                          "pull_requests": [{"number": n} for n in prs]}}


def workflow_run(conclusion="failure", branch="main", prs=(), name="CI"):
    return {"action": "completed", "repository": REPO,
            "workflow_run": {"name": name, "status": "completed", "conclusion": conclusion, "head_branch": branch,
                             "head_sha": SHA, "pull_requests": [{"number": n} for n in prs]}}


def push(ref="refs/heads/main", after=SHA, deleted=False):
    return {"ref": ref, "after": after, "deleted": deleted, "pusher": {"name": "alice"},
            "commits": [{"message": "a"}, {"message": "b"}], "repository": REPO}


def issue(action="opened", number=9, label=None):
    p = {"action": action, "issue": {"number": number, "title": "A bug", "user": {"login": "bob"}},
         "repository": REPO}
    if label:
        p["label"] = {"name": label}
    return p
