"""Differential oracle for gh-watch-receiver.py (code health, #1441): load_required and the Server start-up and draft
memory against a frozen copy of the receiver as it was before they were split, on seeded files and seeded draft
sequences. Run with the other gh-watch tests (area "receiveroracle" in test_gh_watch.py). Nothing here calls GitHub;
the servers bind an ephemeral loopback port and are closed at once."""
import os
import random
import shutil
import socket
import sys
import tempfile
import types
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path
from gh_watch_testlib import ghw, RECEIVER  # noqa: E402

FROZEN_SOURCE = r'''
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

    def __post_init__(self):
        os.makedirs(self.out_dir, mode=0o700, exist_ok=True)
        self.fd = os.open(os.path.join(self.out_dir, "gh-watch.log"), os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
        # the feed room (#1404): GitHub events as marked, bounded data lines, never the lobby
        self.feed = None
        if self.feed_room and self.klatch_bin:
            self.feed = FEED.Feed(lambda line: self.klatch(["post", self.feed_room, line])[0] == 0, time.monotonic,
                                  rate=self.feed_rate or FEED.DEFAULT_RATE, log=lambda text: self.log("INFO", text))

    def feed_event(self, event, payload, state):
        if self.feed:
            self.feed.offer(FEED.events(event, payload, state, clean))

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

    def klatch(self, args, member=None):
        """The only program this file runs: `klatch ARGS` as the member (or `member`, the claim holder), with the
        caller's KLATCH_HOME. Returns (returncode, stderr text); (-1, "") when it could not run at all."""
        env = dict(os.environ)
        env["KLATCH_NAME"] = member or self.member
        try:
            r = subprocess.run([self.klatch_bin] + list(args), env=env, timeout=15, check=False,
                               stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
        except (OSError, subprocess.SubprocessError) as e:
            sys.stderr.write("gh-watch: klatch %s failed: %s\n" % (args[0], type(e).__name__))
            sys.stderr.flush()
            return -1, ""
        return r.returncode, r.stderr.decode("utf-8", "replace")

    def post(self, line):
        self.klatch(["post", self.room, line])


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
    if not stat.S_ISREG(st.st_mode):
        return None, "it is not a regular file"
    if st.st_mode & 0o077:
        return None, "it must be mode 0600 (no group or world access); run: chmod 600 FILE"
    if st.st_uid != os.getuid():
        return None, "it is not owned by this user"
    if st.st_size > REQUIRED_MAX_BYTES:
        return None, "it is larger than %d bytes" % REQUIRED_MAX_BYTES
    try:
        with open(path, "rb") as f:
            lines = f.read(REQUIRED_MAX_BYTES + 1).decode("utf-8").splitlines()
    except (OSError, UnicodeDecodeError) as e:
        return None, "cannot read it: %s" % (e.strerror if isinstance(e, OSError) else "not UTF-8 text")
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
    def __init__(self, listen, secret, sink, max_body, drafts_path=None, required_path=None):
        """`listen` is (address, socket family); `drafts_path` is where the draft memory is kept (none: memory only);
        `required_path` is the required check list read once now (none: alert on every failed check)."""
        addr, self.address_family = listen
        super().__init__(addr, Handler)
        self.secret, self.sink, self.max_body = secret, sink, max_body
        self.seen = collections.OrderedDict()
        self.state = State()
        self.drafts_path = drafts_path
        if drafts_path:
            for n in load_drafts(drafts_path):
                self.state.set_draft(n, True)
        self.saved_drafts = list(self.state.drafts)
        if required_path:
            self.state.required, problem = load_required(required_path)
            if problem:
                sink.log("ALERT", "%s unusable, alerting on every failed check: %s" % (REQUIRED_FILE, problem))
            elif self.state.required:
                sink.log("INFO", "%s read: %d required check names" % (REQUIRED_FILE, len(self.state.required)))

    def save_drafts_if_changed(self):
        now = list(self.state.drafts)
        if self.drafts_path and now != self.saved_drafts and save_drafts(self.drafts_path, now):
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


def _check_member_room(a):
    if a.klatch_bin:
        if not (_plain(a.as_member) and _plain(a.room)):
            return "--klatch-bin needs --as-member and --room (plain names)"
    elif a.as_member or a.room:
        return "--as-member and --room need --klatch-bin"
    return None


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


ARG_CHECKS = (_check_out_dir, _check_member_room, _check_feed, _check_max_body, _check_klatch_home, _check_claim_timing)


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
        holder = holder_name(a.as_member, os.getpid())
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
    sink = Sink(a.out_dir, a.klatch_bin, a.as_member, a.room, a.post_min, a.feed_room, a.feed_rate)
    try:
        server = Server(((a.bind, a.port), family), secret, sink, a.max_body,
                        os.path.join(a.out_dir, DRAFTS_FILE), os.path.join(a.out_dir, REQUIRED_FILE))
    except OSError as e:
        sys.stderr.write("gh-watch: cannot listen: %s\n" % e.strerror)
        return 2
    return Receiver(a, sink, server).run()


def main(argv):
    a = build_parser().parse_args(argv)
    ip, secret, err = check_args(a)
    if err:
        sys.stderr.write("gh-watch: %s\n" % err)
        return 2
    return serve(a, ip, secret)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
'''

old = types.ModuleType("ghw_frozen")
old.__file__ = RECEIVER  # the siblings are loaded by path next to the real file
exec(compile(FROZEN_SOURCE, "gh-watch-receiver.frozen", "exec"), old.__dict__)


def pick(rng, seq):
    return seq[rng.randrange(len(seq))]


def slurp(path):
    if not os.path.exists(path):
        return None
    with open(path) as f:
        return f.read()


class FakeSink:
    def __init__(self):
        self.lines = []

    def log(self, severity, text):
        self.lines.append((severity, text))


def required_content(rng):
    parts = []
    for _ in range(rng.randrange(0, 8)):
        parts.append(pick(rng, ("lint", "unit  ", "  # note", "# c", "", "   ", "test (ubuntu-latest)", "a\x07b",
                                "x" * 300, "lint", "\ttab", "name with spaces")))
    return pick(rng, ("\n", "\r\n")).join(parts) + pick(rng, ("", "\n"))


def make_required(rng, path):
    """Create one of the file shapes load_required distinguishes at `path`; returns a label."""
    kind = rng.randrange(14)
    if kind == 0:
        return "absent"
    if kind == 1:
        os.mkdir(path)
        return "dir"
    if kind == 2:
        target = path + ".target"
        with open(target, "w") as f:
            f.write("lint\n")
        os.chmod(target, 0o600)
        os.symlink(target, path)
        return "symlink"
    if kind == 3:
        with open(path, "wb") as f:
            f.write(pick(rng, (b"\xff\xfe\x00bad", b"lint\n\xc3(", b"\x80")))
        os.chmod(path, 0o600)
        return "not-utf8"
    if kind == 4:
        size = pick(rng, (ghw.REQUIRED_MAX_BYTES, ghw.REQUIRED_MAX_BYTES + 1, ghw.REQUIRED_MAX_BYTES - 1))
        with open(path, "w") as f:
            f.write("x" * size)
        os.chmod(path, 0o600)
        return "size%d" % (size - ghw.REQUIRED_MAX_BYTES)
    if kind == 5:
        count = pick(rng, (ghw.REQUIRED_MAX_NAMES, ghw.REQUIRED_MAX_NAMES + 1, 499))
        with open(path, "w") as f:
            f.write("\n".join("c%d" % i for i in range(count)) + "\n")
        os.chmod(path, 0o600)
        return "names%d" % count
    with open(path, "w", encoding="utf-8") as f:
        f.write(required_content(rng))
    os.chmod(path, pick(rng, (0o600, 0o600, 0o600, 0o644, 0o640, 0o700, 0o660, 0o606)))
    return "text"


class RequiredOracleTests(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.mkdtemp(prefix="ghw-oracle-")
        self.addCleanup(shutil.rmtree, self.t, True)

    def test_load_required_matches_on_seeded_files(self):
        labels, problems = set(), set()
        for seed in range(500):
            rng = random.Random(seed)
            path = os.path.join(self.t, "req-%d" % seed)
            labels.add(make_required(rng, path))
            got, want = ghw.load_required(path), old.load_required(path)
            self.assertEqual(got, want, (seed, path))
            problems.add(got[1])
        self.assertTrue({"absent", "dir", "symlink", "not-utf8", "text"} <= labels, labels)
        self.assertGreaterEqual(len(problems), 6, problems)

    def test_load_required_matches_when_the_owner_differs(self):
        path = os.path.join(self.t, "req")
        with open(path, "w") as f:
            f.write("lint\n")
        os.chmod(path, 0o600)
        with mock.patch("os.getuid", return_value=os.getuid() + 1):
            got, want = ghw.load_required(path), old.load_required(path)
        self.assertEqual(got, want)
        self.assertEqual(got[1], "it is not owned by this user")

    def test_load_required_matches_when_stat_or_read_fails(self):
        through_a_file = os.path.join(self.t, "plain", "child")
        with open(os.path.join(self.t, "plain"), "w") as f:
            f.write("x")
        got, want = ghw.load_required(through_a_file), old.load_required(through_a_file)
        self.assertEqual(got, want)
        self.assertTrue(got[1].startswith("cannot read it"))
        path = os.path.join(self.t, "req")
        with open(path, "w") as f:
            f.write("lint\n")
        os.chmod(path, 0o600)
        with mock.patch("builtins.open", side_effect=PermissionError(13, "Permission denied")):
            got, want = ghw.load_required(path), old.load_required(path)
        self.assertEqual(got, want)
        self.assertEqual(got[1], "cannot read it: Permission denied")


def listen():
    return ("127.0.0.1", 0), socket.AF_INET


class ServerOracleTests(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.mkdtemp(prefix="ghw-oracle-")
        self.addCleanup(shutil.rmtree, self.t, True)

    def build(self, mod, drafts, required, ctor):
        sink = FakeSink()
        srv = ctor(mod, sink, drafts, required)
        self.addCleanup(srv.server_close)
        return srv, sink

    def old_ctor(self, mod, sink, drafts, required):
        return mod.Server(listen(), b"s3cret", sink, 4096, drafts, required)

    def snapshot(self, srv, sink):
        return (list(srv.state.drafts), srv.state.required, list(srv.saved_drafts), srv.drafts_path, srv.secret,
                srv.max_body, srv.address_family, list(srv.seen), sink.lines)

    def test_startup_matches_over_draft_and_required_files(self):
        for seed in range(150):
            rng = random.Random(seed)
            drafts = pick(rng, (None, os.path.join(self.t, "d%d.json" % seed)))
            if drafts and rng.random() < 0.8:
                with open(drafts, "w") as f:
                    f.write(pick(rng, ('{"drafts": [3, 4, true, "x", 5]}', "not json", "[]", '{"drafts": 4}',
                                       '{"drafts": []}')))
            required = pick(rng, (None, os.path.join(self.t, "r%d" % seed)))
            if required:
                make_required(rng, required)
            got = self.build(ghw, drafts, required, self.ctor)
            want = self.build(old, drafts, required, self.old_ctor)
            self.assertEqual(self.snapshot(*got), self.snapshot(*want), seed)

    def ctor(self, mod, sink, drafts, required):
        return mod.Server(listen(), (b"s3cret", 4096), sink, (drafts, required))

    def test_startup_logs_each_required_outcome(self):
        seen = set()
        for name, content, mode in (("bad", "lint\n", 0o644), ("good", "lint\nunit\n", 0o600), ("none", "# x\n", 0o600)):
            path = os.path.join(self.t, name)
            with open(path, "w") as f:
                f.write(content)
            os.chmod(path, mode)
            got = self.build(ghw, None, path, self.ctor)
            want = self.build(old, None, path, self.old_ctor)
            self.assertEqual(got[1].lines, want[1].lines)
            seen.add(tuple(sev for sev, _ in got[1].lines))
        self.assertEqual(seen, {("ALERT",), ("INFO",), ()})

    def test_draft_memory_matches_over_seeded_sequences(self):
        saved_any = failed_any = False
        for seed in range(120):
            rng = random.Random(seed)
            dirs = pick(rng, ("ok", "ok", "ok", "missing"))
            base = self.t if dirs == "ok" else os.path.join(self.t, "nope")
            paths = [os.path.join(base, "n%d.json" % seed) if dirs == "ok" else os.path.join(base, "n.json"),
                     os.path.join(base, "o%d.json" % seed) if dirs == "ok" else os.path.join(base, "o.json")]
            srvs = [self.build(ghw, paths[0], None, self.ctor)[0], self.build(old, paths[1], None, self.old_ctor)[0]]
            for _ in range(rng.randrange(1, 12)):
                n, flag = rng.randrange(1, 8), rng.random() < 0.6
                for s in srvs:
                    s.state.set_draft(n, flag)
                    s.save_drafts_if_changed()
                self.assertEqual(srvs[0].saved_drafts, srvs[1].saved_drafts, seed)
                a, b = slurp(paths[0]), slurp(paths[1])
                self.assertEqual(a, b, seed)
                saved_any = saved_any or a is not None
                failed_any = failed_any or (dirs == "missing")
        self.assertTrue(saved_any and failed_any)

    def test_no_drafts_path_never_writes(self):
        got = self.build(ghw, None, None, self.ctor)[0]
        got.state.set_draft(3, True)
        got.save_drafts_if_changed()
        self.assertEqual(got.saved_drafts, [])
        self.assertEqual(os.listdir(self.t), [])


if __name__ == "__main__":
    unittest.main(verbosity=1)
