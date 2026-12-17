#!/usr/bin/env python3
"""Receiver and digest for the webhook-driven GitHub watcher (#1329). Python 3 standard library only; run it with
`python3 -I` (the launcher proto/scripts/gh-watch does).

It listens on loopback for events that `gh webhook forward` delivers, verifies each one, turns it into at most a few
one-line notes (INFO or ALERT) and appends them to a log file (and, optionally, posts them to a klatch room).

Read-only by construction: it makes no call to GitHub, runs no other program than the one optional klatch post, and
treats every character of every payload as data (never run, never built into a command, control characters removed,
fields truncated). A test (SourceTests in test_gh_watch_digest.py) asserts the absence of any GitHub call or HTTP
client in this file and in the modules it loads.

The digest (gh-watch-digest.py), the watcher claim (gh-watch-claim.py) and the feed lines (gh-watch-feed.py) live next
to this file and are loaded by path; their names are re-exported here, so `ghw.digest`, `ghw.ClaimKeeper` and the rest
are unchanged for the tests and for any reader of this module.
"""
import argparse
import collections
import dataclasses
import datetime
import hashlib
import hmac
import importlib.util
import ipaddress
import json
import os
import re
import socket
import stat
import signal
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

# every event the receiver accepts; anything else is answered 200 "ignored" and dropped
ALLOWED_EVENTS = ("pull_request", "check_run", "workflow_run", "push", "issues", "issue_comment", "ping")
DEFAULT_MAX_BODY = 1024 * 1024
SIGNATURE_PREFIX = "sha256="
PLAIN_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._:-]*")


def load_sibling(filename, name):
    """A module next to this file, loaded by path because `python3 -I` has no script dir on sys.path (#1404)."""
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), filename)
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def load_feed():
    """The feed module (gh-watch-feed.py, next to this file)."""
    return load_sibling("gh-watch-feed.py", "gh_watch_feed")


FEED = load_feed()
DIGEST = load_sibling("gh-watch-digest.py", "gh_watch_digest")
CLAIM = load_sibling("gh-watch-claim.py", "gh_watch_claim")

FAIL_CONCLUSIONS, FIELD_MAX = DIGEST.FAIL_CONCLUSIONS, DIGEST.FIELD_MAX
LINE_MAX, SEEN_MAX = DIGEST.LINE_MAX, DIGEST.SEEN_MAX
clean, get, pr_numbers, State = DIGEST.clean, DIGEST.get, DIGEST.pr_numbers, DIGEST.State
default_branch, short, digest = DIGEST.default_branch, DIGEST.short, DIGEST.digest
CLAIM_NAME, CLAIM_TTL, CLAIM_RENEW = CLAIM.CLAIM_NAME, CLAIM.CLAIM_TTL, CLAIM.CLAIM_RENEW
CLAIM_REASON = CLAIM.CLAIM_REASON
REFUSED_PREFIX, CLAIM_TEXT, ClaimKeeper = CLAIM.REFUSED_PREFIX, CLAIM.CLAIM_TEXT, CLAIM.ClaimKeeper
claim_clock, claim_home_ok, holder_name = CLAIM.claim_clock, CLAIM.claim_home_ok, CLAIM.holder_name


def check_bind(addr):
    try:
        ip = ipaddress.ip_address(addr)
    except ValueError:
        return None
    return ip if ip.is_loopback else None


def check_secret_file(path):
    """The secret bytes, or an error string. The file must be a regular file, owned by this user, mode 0600 (no group
    or other access) and not empty."""
    try:
        st = os.stat(path)
    except OSError as e:
        return None, "cannot read the secret file: %s" % e.strerror
    if not stat.S_ISREG(st.st_mode):
        return None, "the secret file is not a regular file"
    if st.st_mode & 0o077:
        return None, "the secret file must be mode 0600 (no group or world access); run: chmod 600 FILE"
    if st.st_uid != os.getuid():
        return None, "the secret file is not owned by this user"
    with open(path, "rb") as f:
        secret = f.read().strip()
    if not secret:
        return None, "the secret file is empty"
    return secret, None


@dataclasses.dataclass(eq=False)  # eq=False: compared and hashed by identity, as a plain class is
class Sink:
    out_dir: object
    klatch_bin: object
    member: object
    room: object
    post_min: object
    feed_room: object = None
    feed_rate: object = None
    identity_file: object = None  # a verified member's bundle file (#1337): the post command's environment only

    def __post_init__(self):
        os.makedirs(self.out_dir, mode=0o700, exist_ok=True)
        self.unsent = collections.deque(maxlen=UNSENT_MAX)  # notes the room refused (#1337)
        self.post_fails, self.first_fail, self.last_fail, self.last_fail_logged = 0, None, None, None
        self.last_ok = self.last_event = None
        self._told_coordinator = None
        self.fd = os.open(os.path.join(self.out_dir, "gh-watch.log"), os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
        # the feed room (#1404): GitHub events as marked, bounded data lines, never the lobby
        self.feed = None
        if self.feed_room and self.klatch_bin:
            self.feed = FEED.Feed(lambda line: self.klatch(["post", self.feed_room, line])[0] == 0, time.monotonic,
                                  rate=self.feed_rate or FEED.DEFAULT_RATE, log=lambda text: self.log("INFO", text))

    def feed_event(self, event, payload, state):
        if self.feed:
            # a green line kept after a failed post (#2542) waits while its head is no longer green
            self.feed.offer(FEED.events(event, payload, state, clean),
                            lambda key: key[2] != "green" or state.is_green(key[1], key[3]))

    def log(self, severity, text):
        """One line in gh-watch.log, never posted to the room (the watcher's own state, not a GitHub event)."""
        now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        # one unbuffered write per line, so `tail -F` sees it at once and a crash never leaves half a line
        os.write(self.fd, ("%s %s %s\n" % (now, severity, text)).encode("utf-8", "replace"))

    def _posted(self, severity):
        """Whether a note of this severity goes to the room as well: only with a klatch binary, at or above post_min."""
        if not self.klatch_bin:
            return False
        return severity == "ALERT" or self.post_min == "INFO"

    def emit(self, severity, text, post_text=None):
        """The log gets `text`; the room gets `post_text` (the fixed template, #1337), which defaults to `text`."""
        self.log(severity, text)
        if self._posted(severity):
            self.post("%s %s" % (severity, text if post_text is None else post_text))

    def klatch(self, args, member=None, answer=None, identity=None):
        """The only program this file runs: `klatch ARGS` as the member (or `member`, the claim holder), with the
        caller's KLATCH_HOME. Returns (returncode, stderr text); (-1, "") when it could not run at all. Standard
        output is dropped unless a list is given as `answer`, which gets it. `identity` is another member's bundle
        file, already checked, used instead of ours."""
        env = dict(os.environ)
        env.pop(CLAIM.IDENTITY_ENV, None)
        env.pop("KLATCH_IDENTITY_FILE", None)  # a stray one never meets a typed name, and ours is set below only
        if identity:
            env.pop("KLATCH_NAME", None)
            env["KLATCH_IDENTITY_FILE"] = identity
        elif self.identity_file:
            # a verified member (#1337): the bundle names the member, so no typed name goes with it (klatch refuses both)
            env.pop("KLATCH_NAME", None)
            problem = CLAIM.check_identity_file(self.identity_file)  # again at each use: the file may have changed
            if problem:
                self._identity_problem(problem)
                return -1, ""
            env["KLATCH_IDENTITY_FILE"] = self.identity_file
        else:
            env["KLATCH_NAME"] = member or self.member
        try:
            r = subprocess.run([self.klatch_bin] + list(args), env=env, timeout=15, check=False,
                               stdin=subprocess.DEVNULL, stderr=subprocess.PIPE,
                               stdout=subprocess.DEVNULL if answer is None else subprocess.PIPE)
        except (OSError, subprocess.SubprocessError) as e:
            sys.stderr.write("gh-watch: klatch %s failed: %s\n" % (args[0], type(e).__name__))
            sys.stderr.flush()
            return -1, ""
        if answer is not None:
            answer.append(r.stdout.decode("utf-8", "replace"))
        return r.returncode, r.stderr.decode("utf-8", "replace")

    def drop_credential_end(self):
        """Forget an earlier receiver's answers, which may be about other credentials."""
        for name in (CREDENTIAL_STATE_FILE, COORDINATOR_STATE_FILE):
            self._drop_state(name)

    def _drop_state(self, name):
        try:
            os.unlink(os.path.join(self.out_dir, name))
        except OSError:
            pass

    def read_credential_end(self, coordinator=None):
        """Ask when the bundle's own credential ends (#2864) and record it for `gh-watch status`, which never opens the
        store. A failed or odd answer (an older klatch, a keyless bundle) keeps what was last read. With `coordinator`,
        that bundle file is asked about instead: this one read-only question is all it is ever used for."""
        name = CREDENTIAL_STATE_FILE
        if coordinator:
            name = COORDINATOR_STATE_FILE
            problem = CLAIM.check_identity_file(coordinator)  # again at each use: rotation replaces the file
            if problem:
                self._drop_state(name)
                if problem != self._told_coordinator:
                    self.log("ALERT", "coordinator identity file refused, not showing its credential end: %s" % problem)
                self._told_coordinator = problem
                return
            self._told_coordinator = None
        for args in (["credential-end", "--warn-from"], ["credential-end"]):  # the second is for an older klatch
            answer = []
            if self.klatch(args, answer=answer, identity=coordinator)[0] == 0:
                break
        else:
            return
        found = re.fullmatch(r"none|([0-9]{1,12})(?: (-?[0-9]{1,12}))?", answer[0].strip())
        if not found:
            return
        ends, warn_from = found.groups()
        state = {"ends": None if ends is None else int(ends), "read": time.time()}
        if warn_from is not None:
            state["warn_from"] = int(warn_from)
        save_json(os.path.join(self.out_dir, name), state)

    def _identity_problem(self, problem):
        """One ALERT per distinct refusal (fixed text, no path), nothing posted."""
        if problem != getattr(self, "_told", None):
            self._told = problem
            self.log("ALERT", "identity file refused, posting nothing: %s" % problem)

    def post(self, line):
        """Post one note to the room. A refused or failed post is never lost silently (#1337): it is logged as an ALERT
        with klatch's own reason, kept (at most UNSENT_MAX, in memory, oldest dropped first) and sent again, oldest
        first, with the next note; post-state.json records the outcome for `gh-watch status`."""
        self.unsent.append(line)
        self._touch_state(event=True)
        while self.unsent:
            rc, err = self.klatch(["post", self.room, self.unsent[0]])
            if rc != 0:
                self._post_failed(rc, err)
                return
            self.unsent.popleft()
            self._post_worked()
        self._touch_state()

    def _post_worked(self):
        if self.post_fails:
            self.log("INFO", "post to the room works again after %d failed tries" % self.post_fails)
        self.post_fails, self.first_fail, self.last_fail_logged = 0, None, None
        self.last_ok = time.time()

    def _post_failed(self, rc, err):
        now = time.time()
        self.post_fails += 1
        self.first_fail = self.first_fail or now
        self.last_fail = now
        # one line when it starts and then one per POST_FAIL_LOG_EVERY seconds, so a dead credential is loud, not a flood
        if self.last_fail_logged is None or now - self.last_fail_logged >= POST_FAIL_LOG_EVERY:
            self.last_fail_logged = now
            self.log("ALERT", "post to the room failed (%d since the last one that worked, %d kept unsent), retrying with "
                     "the next note: %s" % (self.post_fails, len(self.unsent), self._why(rc, err)))
        self._touch_state()

    @staticmethod
    def _why(rc, err):
        """klatch's own first stderr line as inert bounded text (it is the tool's text, not a payload's), else a fixed one."""
        first = clean(next((ln for ln in err.splitlines() if ln.strip()), ""), 160)
        return first or ("klatch could not run" if rc == -1 else "klatch exited %d with no message" % rc)

    def _touch_state(self, event=False):
        """Rewrite post-state.json (atomic, mode 0600): the receiver's own record of the post path, read by `gh-watch
        status` instead of the store. A failed write is not an error for the receiver."""
        if event:
            self.last_event = time.time()
        state = {"last_ok": self.last_ok, "first_fail": self.first_fail, "last_fail": self.last_fail,
                 "last_event": self.last_event, "fails": self.post_fails, "unsent": len(self.unsent)}
        save_json(os.path.join(self.out_dir, POST_STATE_FILE), state)


def signature_ok(secret, body, sent):
    """The X-Hub-Signature-256 header `sent` is `sha256=` and the HMAC-SHA256 of `body` under `secret`, compared in
    constant time."""
    want = SIGNATURE_PREFIX + hmac.new(secret, body, hashlib.sha256).hexdigest()
    return sent.startswith(SIGNATURE_PREFIX) and hmac.compare_digest(sent.encode(), want.encode())


def headers_ok(event, delivery):
    return bool(re.fullmatch(r"[A-Za-z0-9-]{1,64}", delivery)) and bool(re.fullmatch(r"[a-z_]{1,40}", event))


def remember(seen, delivery):
    seen[delivery] = True
    while len(seen) > SEEN_MAX:
        seen.popitem(last=False)


POST_STATE_FILE = "post-state.json"
CREDENTIAL_STATE_FILE = "credential-state.json"
COORDINATOR_STATE_FILE = "coordinator-" + CREDENTIAL_STATE_FILE  # the coordinator's, read the same way
CREDENTIAL_READ_EVERY = 600
UNSENT_MAX = 32
POST_FAIL_LOG_EVERY = 600


def save_json(path, data):
    """Write `data` as JSON atomically (temp file in the same directory, mode 0600, then rename). False on failure."""
    tmp = "%s.%d.tmp" % (path, os.getpid())
    try:
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(data, f)
        os.replace(tmp, path)
        return True
    except OSError:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        return False


DRAFTS_FILE = "drafts.json"


def load_drafts(path):
    """The remembered draft PR numbers from `path` (#1333): [] when the file is missing, unreadable, not JSON or not the
    expected shape; anything in it that is not a plain integer is dropped. A damaged file never stops the receiver."""
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except (OSError, ValueError):
        return []
    items = data.get("drafts") if isinstance(data, dict) else None
    if not isinstance(items, list):
        return []
    return [n for n in items if isinstance(n, int) and not isinstance(n, bool)][-SEEN_MAX:]


def save_drafts(path, numbers):
    """Write the draft numbers atomically (temp file in the same directory, mode 0600, then rename). False when it could
    not be written: the memory is a convenience, so a failed write is not an error for the receiver."""
    tmp = "%s.%d.tmp" % (path, os.getpid())
    try:
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump({"drafts": list(numbers)}, f)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)
        return True
    except OSError:
        try:
            os.unlink(tmp)
        except OSError:
            pass
        return False


REQUIRED_FILE = "required-checks.txt"
REQUIRED_MAX_BYTES = 64 * 1024
REQUIRED_MAX_NAMES = 500


def _required_file_problem(st):
    """The fixed-text reason the stat of the required check list cannot be trusted, else None."""
    if not stat.S_ISREG(st.st_mode):
        return "it is not a regular file"
    if st.st_mode & 0o077:
        return "it must be mode 0600 (no group or world access); run: chmod 600 FILE"
    if st.st_uid != os.getuid():
        return "it is not owned by this user"
    if st.st_size > REQUIRED_MAX_BYTES:
        return "it is larger than %d bytes" % REQUIRED_MAX_BYTES
    return None


def _read_required_lines(path):
    """(lines, None) of the required check list, or (None, the fixed-text reason it could not be read)."""
    try:
        with open(path, "rb") as f:
            return f.read(REQUIRED_MAX_BYTES + 1).decode("utf-8").splitlines(), None
    except (OSError, UnicodeDecodeError) as e:
        return None, "cannot read it: %s" % (e.strerror if isinstance(e, OSError) else "not UTF-8 text")


def load_required(path):
    """(names, problem) for the required check list (#1333, limit 2) at `path`: one check name per line, blank lines and
    lines starting with # skipped. `names` is a frozenset of names cleaned as the digest cleans a payload's, or None
    when every failed check should alert: the file is absent or lists nothing (problem None, today's behaviour), or it
    cannot be trusted (problem is a fixed-text reason: not a regular file or a symlink, not owned by this user, group or
    world accessible, too large, too many names, not UTF-8, unreadable). Fails closed: never fewer alerts than before."""
    try:
        st = os.lstat(path)
    except FileNotFoundError:
        return None, None
    except OSError as e:
        return None, "cannot read it: %s" % e.strerror
    problem = _required_file_problem(st)
    if problem:
        return None, problem
    lines, problem = _read_required_lines(path)
    if problem:
        return None, problem
    return _required_names(lines)


def _required_names(lines):
    """(names, problem) of the check names in `lines`: comments and blank lines skipped, cleaned, none listed is None."""
    names = frozenset(clean(ln.strip()) for ln in lines if ln.strip() and not ln.lstrip().startswith("#"))
    if len(names) > REQUIRED_MAX_NAMES:
        return None, "it lists more than %d names" % REQUIRED_MAX_NAMES
    return (names or None), None


class Handler(BaseHTTPRequestHandler):
    server_version = "gh-watch"
    sys_version = ""
    timeout = 10

    def log_message(self, fmt, *args):  # no per-request access log (it could carry payload-derived text)
        pass

    def reply(self, code, text):
        body = (text + "\n").encode()
        self.send_response(code)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        self.close_connection = True

    def do_GET(self):
        self.reply(405, "method not allowed")

    do_PUT = do_DELETE = do_PATCH = do_HEAD = do_OPTIONS = do_GET

    def do_POST(self):
        self.reply(*self._handle_hook())

    def _read_body(self, max_body):
        """(body, None), or (None, (code, text)) when the Content-Length is missing, negative or too large."""
        try:
            length = int(self.headers.get("Content-Length", ""))
        except ValueError:
            return None, (411, "length required")
        if length < 0:
            return None, (400, "bad length")
        if length > max_body:
            return None, (413, "body too large")
        return self.rfile.read(length), None

    def _screen(self, srv):
        """The event and delivery id, or a reply: bad headers, an event not watched, or a delivery already seen."""
        event = self.headers.get("X-GitHub-Event", "")
        delivery = self.headers.get("X-GitHub-Delivery", "")
        if not headers_ok(event, delivery):
            return None, None, (400, "bad headers")
        if event not in ALLOWED_EVENTS:
            return None, None, (200, "ignored")
        if delivery in srv.seen:
            return None, None, (200, "duplicate")
        return event, delivery, None

    def _handle_hook(self):
        """The reply to a POST, after verifying and digesting it. Steps in order: path, length, signature, headers,
        JSON; nothing is read from the body before its signature is verified."""
        srv = self.server
        if self.path != "/hook":
            return 404, "not found"
        body, refusal = self._read_body(srv.max_body)
        if refusal:
            return refusal
        if not signature_ok(srv.secret, body, self.headers.get("X-Hub-Signature-256", "")):
            return 401, "bad signature"
        event, delivery, refusal = self._screen(srv)
        if refusal:
            return refusal
        try:
            payload = json.loads(body.decode("utf-8"))
        except (UnicodeDecodeError, ValueError):
            return 400, "bad json"
        remember(srv.seen, delivery)
        notes = DIGEST.digest_notes(event, payload, srv.state)
        srv.save_drafts_if_changed()
        for severity, text, fixed in notes:
            srv.sink.emit(severity, text, fixed)
        srv.sink.feed_event(event, payload, srv.state)
        return 200, "ok"


class Server(HTTPServer):
    def __init__(self, listen, auth, sink, paths=(None, None)):
        """`listen` is (address, socket family); `auth` is (webhook secret, largest accepted body); `paths` is
        (drafts_path, required_path): `drafts_path` is where the draft memory is kept (none: memory only);
        `required_path` is the required check list read once now (none: alert on every failed check)."""
        addr, self.address_family = listen
        super().__init__(addr, Handler)
        self.secret, self.max_body = auth
        self.sink = sink
        self.seen = collections.OrderedDict()
        self.state = State()
        self.drafts_path, required_path = paths
        self._restore_drafts()
        self._restore_required(required_path)

    def _restore_drafts(self):
        if self.drafts_path:
            for n in load_drafts(self.drafts_path):
                self.state.set_draft(n, True)
        self.saved_drafts = list(self.state.drafts)

    def _restore_required(self, required_path):
        if not required_path:
            return
        self.state.required, problem = load_required(required_path)
        if problem:
            self.sink.log("ALERT", "%s unusable, alerting on every failed check: %s" % (REQUIRED_FILE, problem))
        elif self.state.required:
            self.sink.log("INFO", "%s read: %d required check names" % (REQUIRED_FILE, len(self.state.required)))

    def _drafts_changed(self, now):
        return bool(self.drafts_path) and now != self.saved_drafts

    def save_drafts_if_changed(self):
        now = list(self.state.drafts)
        if self._drafts_changed(now) and save_drafts(self.drafts_path, now):
            self.saved_drafts = now


def build_parser():
    ap = argparse.ArgumentParser(prog="gh-watch-receiver", description="Loopback receiver and digest for forwarded "
                                 "GitHub webhooks (read-only; see PR-SWEEP.md).")
    ap.add_argument("--secret-file", required=True, help="file holding the webhook secret, mode 0600")
    ap.add_argument("--out-dir", required=True, help="directory for gh-watch.log (created mode 0700)")
    ap.add_argument("--bind", default="127.0.0.1", help="loopback address only (default 127.0.0.1)")
    ap.add_argument("--port", type=int, default=8787, help="port (0 picks a free one; default 8787)")
    ap.add_argument("--max-body", type=int, default=DEFAULT_MAX_BODY, help="largest accepted body in bytes")
    ap.add_argument("--klatch-bin", help="installed klatch binary used to post each note (optional)")
    ap.add_argument("--as-member", help="member name the posts are made as (needs --klatch-bin)")
    ap.add_argument("--identity-file", help="a credential bundle file (mode 0600, outside any git repository, not under "
                    "~/.claude) the posts are made with instead of --as-member (needs --klatch-bin; also read from "
                    "$%s, which the receiver then removes from its own environment)" % CLAIM.IDENTITY_ENV)
    ap.add_argument("--coordinator-identity-file", help="the coordinator's credential bundle file, used only to ask when "
                    "its credential ends, for gh-watch status (needs --klatch-bin; also read from $%s)"
                    % CLAIM.COORDINATOR_IDENTITY_ENV)
    ap.add_argument("--room", help="room the posts go to (needs --klatch-bin)")
    ap.add_argument("--feed-room", help="room that gets PR opened, ready, merged, checks failed and main red as marked "
                    "data lines (needs --klatch-bin; documented name: %s; never the lobby)" % FEED.FEED_ROOM)
    ap.add_argument("--feed-rate", type=int, default=FEED.DEFAULT_RATE,
                    help="most feed lines posted per minute (default %d)" % FEED.DEFAULT_RATE)
    ap.add_argument("--no-claim", action="store_true", help="do not hold the %s claim (needs --klatch-bin to be on)"
                    % CLAIM_NAME)
    ap.add_argument("--claim-ttl", type=int, default=CLAIM_TTL, help="seconds the claim lasts (default %d)" % CLAIM_TTL)
    ap.add_argument("--claim-renew", type=int, default=CLAIM_RENEW,
                    help="seconds between renewals, shorter than the ttl (default %d)" % CLAIM_RENEW)
    ap.add_argument("--post-min", choices=("INFO", "ALERT"), default="INFO", help="lowest severity posted")
    return ap


# The argument checks, in order: each takes the parsed arguments and returns the refusal (written as `gh-watch: TEXT`,
# exit 2) or None. The bind address is checked before them and the secret file after them (see check_args).

def _check_out_dir(a):
    if "/.klatch" in os.path.abspath(a.out_dir) + "/":
        return "refusing an --out-dir inside .klatch (never the live store)"
    return None


def _plain(name):
    return bool(name) and PLAIN_NAME.fullmatch(name) is not None


def _member_named(a):
    return bool(a.identity_file) or _plain(a.as_member)


def _without_klatch_bin(a):
    if any((a.as_member, a.room, a.identity_file)):
        return "--as-member, --identity-file and --room need --klatch-bin"
    if a.coordinator_identity_file:
        return "--coordinator-identity-file needs --klatch-bin"
    return None


def _with_klatch_bin(a):
    if not (_plain(a.room) and _member_named(a)):
        return "--klatch-bin needs --room and one of --as-member or --identity-file (plain names)"
    return None


def _check_member_room(a):
    if a.identity_file and a.as_member:
        return "--identity-file and --as-member are mutually exclusive (a verified member is named by its bundle)"
    return _with_klatch_bin(a) if a.klatch_bin else _without_klatch_bin(a)


def _check_identity(a):
    return CLAIM.check_identity_file(a.identity_file) if a.identity_file else None


def _check_feed(a):
    if not a.feed_room:
        return None
    # only a seat in the room named FEED_ROOM starts muted (store rule), so no other name is allowed (#1404)
    if not a.klatch_bin or a.feed_room != FEED.FEED_ROOM:
        return ("--feed-room must be the room named %s and needs --klatch-bin (only that room starts muted for "
                "members)" % FEED.FEED_ROOM)
    if not 1 <= a.feed_rate <= 600:
        return "--feed-rate must be between 1 and 600"
    return None


def _check_max_body(a):
    if not 1 <= a.max_body <= 25 * 1024 * 1024:
        return "--max-body must be between 1 and 26214400"
    return None


def _check_klatch_home(a):
    # klatch with no KLATCH_HOME (or one inside .klatch) is the live store, for a post as much as for the claim
    if a.klatch_bin and not claim_home_ok(os.environ):
        return ("refusing --klatch-bin: KLATCH_HOME is unset or inside .klatch (the status room is an isolated store, "
                "never ~/.klatch); set KLATCH_HOME to the factory store's home")
    return None


def _check_claim_timing(a):
    if not 1 <= a.claim_renew < a.claim_ttl <= 300:
        return "need 1 <= --claim-renew < --claim-ttl <= 300"
    return None


ARG_CHECKS = (_check_out_dir, _check_member_room, _check_identity, _check_feed, _check_max_body, _check_klatch_home, _check_claim_timing)


def check_args(a):
    """(loopback ip, secret, None), or (None, None, refusal) for the first check that fails."""
    ip = check_bind(a.bind)
    if ip is None:
        return None, None, "refusing to bind %s: only loopback addresses are allowed (see #157/#161)" % clean(a.bind)
    for check in ARG_CHECKS:
        err = check(a)
        if err:
            return None, None, err
    secret, err = check_secret_file(a.secret_file)
    return ip, secret, err


class Receiver:
    """One run of the receiver: the claim (when on), the renew thread, the signals and the serving loop."""

    def __init__(self, a, sink, server):
        self.a, self.sink, self.server = a, sink, server
        self.keeper = None
        self.stopping = threading.Event()
        self.fatal = threading.Event()
        self.stop = threading.Event()

    def shut_down(self):
        # shutdown() waits for serve_forever, so it never runs in a signal handler or on the serving thread; one asked
        # before serve_forever starts makes it return at once
        threading.Thread(target=self.server.shutdown, daemon=True).start()

    def on_term(self, signum, frame):
        self.stopping.set()
        self.shut_down()

    def on_fatal(self):
        # the same line the monitor watches: the keeper logged "retrying", so say that the receiver is stopping (#1605)
        self.sink.log("ALERT", "watcher claim %s lost: another holder has it, stopping the receiver" % CLAIM_NAME)
        self.fatal.set()
        self.shut_down()

    def _take_claim(self):
        """Exit code 2 when another receiver holds the claim, else None (claim held, failed and retried, or off)."""
        a = self.a
        if not a.klatch_bin or a.no_claim:
            return None
        # one holder name per receiver (the pid), so a second receiver with the same --as-member is a different
        # holder and is refused, and one receiver's stop never releases the other's claim
        holder = holder_name(a.as_member, os.getpid()) if a.as_member else None  # a bundle names its own holder
        self.keeper = ClaimKeeper(lambda args: self.sink.klatch(args, holder), claim_clock, a.room, ttl=a.claim_ttl,
                                  interval=a.claim_renew, log=self.sink.log, on_fatal=self.on_fatal)
        if self.keeper.acquire() != "refused":
            return None
        self.sink.log("ALERT", "second receiver refused: another holds the %s claim" % CLAIM_NAME)
        sys.stderr.write("gh-watch: another receiver holds the %s claim in %s; not starting a second one\n"
                         % (CLAIM_NAME, a.room))
        self.server.server_close()
        return 2

    def _renew_loop(self):
        while not self.stop.wait(1.0):
            self.keeper.tick()

    def _read_credential_ends(self):
        if self.a.identity_file:
            self.sink.read_credential_end()
        if self.a.coordinator_identity_file:
            self.sink.read_credential_end(self.a.coordinator_identity_file)

    def _credential_loop(self):
        self._read_credential_ends()
        while not self.stop.wait(CREDENTIAL_READ_EVERY):
            self._read_credential_ends()

    def _watch_credential(self):
        """Only a bundle has a credential; a thread, so a slow klatch never delays serving."""
        self.sink.drop_credential_end()
        if self.a.klatch_bin and (self.a.identity_file or self.a.coordinator_identity_file):
            threading.Thread(target=self._credential_loop, daemon=True).start()

    def _serve(self):
        if self.keeper and not self.stopping.is_set():
            threading.Thread(target=self._renew_loop, daemon=True).start()
        if self.stopping.is_set():
            return
        sys.stdout.write("listening %s:%d\n" % (self.a.bind, self.server.server_address[1]))
        sys.stdout.flush()
        self.server.serve_forever()

    def run(self):
        # installed before the first claim, so a stop that arrives during it still ends in the release below
        for sig in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
            signal.signal(sig, self.on_term)
        try:
            refused = self._take_claim()
            if refused:
                return refused
            self._watch_credential()  # after the claim: a refused second receiver leaves the first one's file
            self._serve()
        finally:
            self.stop.set()
            if self.keeper:
                self.keeper.release()
        if self.fatal.is_set():
            sys.stderr.write("gh-watch: another receiver took the %s claim in %s; stopping\n"
                             % (CLAIM_NAME, self.a.room))
            return 2
        return 0


def serve(a, ip, secret):
    family = socket.AF_INET6 if ip.version == 6 else socket.AF_INET
    sink = Sink(a.out_dir, a.klatch_bin, a.as_member, a.room, a.post_min, a.feed_room, a.feed_rate, a.identity_file)
    if a.identity_file:
        sink.log("INFO", "posting as the member in the identity file; before trusting the feed run klatch who for the "
                 "room with that file in KLATCH_IDENTITY_FILE and check the member shows as credentialed")
    try:
        server = Server(((a.bind, a.port), family), (secret, a.max_body), sink,
                        (os.path.join(a.out_dir, DRAFTS_FILE), os.path.join(a.out_dir, REQUIRED_FILE)))
    except OSError as e:
        sys.stderr.write("gh-watch: cannot listen: %s\n" % e.strerror)
        return 2
    return Receiver(a, sink, server).run()


def main(argv):
    a = build_parser().parse_args(argv)
    # the plist or unit hands the path in the environment; it is taken out at once so the receiver's own environment (and
    # anything it ever starts other than the post, which gets it set explicitly) never carries it
    from_env = os.environ.pop(CLAIM.IDENTITY_ENV, None)
    coordinator_from_env = os.environ.pop(CLAIM.COORDINATOR_IDENTITY_ENV, None)
    os.environ.pop("KLATCH_IDENTITY_FILE", None)
    a.identity_file = a.identity_file or from_env or None
    a.coordinator_identity_file = a.coordinator_identity_file or coordinator_from_env or None
    ip, secret, err = check_args(a)
    if err:
        sys.stderr.write("gh-watch: %s\n" % err)
        return 2
    return serve(a, ip, secret)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
