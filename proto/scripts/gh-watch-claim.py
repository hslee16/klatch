"""The watcher claim of the GitHub watcher (#1338). Loaded by gh-watch-receiver.py by path (`python3 -I` has no script
dir on sys.path); Python 3 standard library only.

The receiver holds this named claim while it is up, so any session sees the watcher in `klatch claims` and the board,
and a lapse (a kill -9, a reboot) is the dead-watcher signal `klatch stuck` reports. Nothing here runs a program: the
keeper is handed the receiver's one klatch call as `run`.
"""
import dataclasses
import os
import stat
import threading
import time

# Renewed every CLAIM_RENEW seconds with a lease of CLAIM_TTL: three intervals, so two renewals can be missed (a slow
# klatch call, a busy store) before the claim lapses, and a dead receiver shows within CLAIM_TTL seconds.
CLAIM_NAME = "watch:gh"
CLAIM_TTL = 90
CLAIM_RENEW = 30
CLAIM_REASON = "gh-watch receiver"

# What `klatch claim` prints on a claim conflict (main() returns the error; exit 1). The binary may print another line
# first (the #513 note that names the installed klatch when the settings name a different one), so the prefix is
# matched at the start of any line, never mid-line.
REFUSED_PREFIX = "Error: refused: "

CLAIM_TEXT = {
    "taken": ("INFO", "watcher claim %s taken"),
    "lost": ("ALERT", "watcher claim %s lost: another holder has it, retrying"),
    "failed": ("ALERT", "watcher claim %s not held: klatch failed, retrying"),
    "refused": ("ALERT", "watcher claim %s not held: another holder has it, retrying"),
}


def _refused(err):
    return any(line.startswith(REFUSED_PREFIX) for line in err.splitlines())


def _outcome_word(state, was_held):
    """The log word for a claim attempt's outcome: a refusal right after holding the claim is a loss."""
    if state == "held":
        return "taken"
    return "lost" if was_held and state == "refused" else state


@dataclasses.dataclass(eq=False)  # eq=False: compared and hashed by identity, as a plain class is
class ClaimKeeper:
    """Holds the named watcher claim (#1338). `run(args)` runs klatch and returns (returncode, stderr); `clock()` is
    seconds (wall time in the receiver, fake in the tests); `log(severity, text)` writes a line to gh-watch.log. A
    refusal is told by the exact prefix `Error: refused: ` that the real binary puts on a claim conflict; nothing else in
    the text is read or trusted, and klatch's text is never logged (the lines are fixed templates).

    The lock guards the flags only and is never held across the klatch call, so a stop is not delayed by a slow call. A
    renewal that finishes after the release releases once more, so the stop never leaves the claim behind."""

    run: object
    clock: object
    room: object
    name: object = CLAIM_NAME
    ttl: object = CLAIM_TTL
    interval: object = CLAIM_RENEW
    log: object = None
    on_fatal: object = None  # called when another holder has the claim and a retry was refused too

    def __post_init__(self):
        self.log = self.log or (lambda severity, text: None)
        self.on_fatal = self.on_fatal or (lambda: None)
        self.last = self.clock()
        self.held = False
        self.closed = False
        self.reported = None  # the last state written to the log, so a repeat is silent
        self.due = self.clock() + self.interval
        self.lock = threading.Lock()

    def _claim(self):
        rc, err = self.run(["claim", self.room, self.name, "--ttl", str(self.ttl), "--shared", "--reason", CLAIM_REASON])
        if rc == 0:
            return "held"
        return "refused" if _refused(err) else "failed"

    def _release(self):
        self.run(["release", self.room, self.name])

    def _report(self, word, quiet_refusal):
        """Log a change of state; a repeat is silent, and so is a refusal when `quiet_refusal`."""
        quiet = quiet_refusal and word == "refused"
        if quiet or word == self.reported:
            return
        self.reported = word
        self.log(*[CLAIM_TEXT[word][0], CLAIM_TEXT[word][1] % self.name])

    def _settle(self, state, quiet_refusal=False):
        """Record a claim attempt's outcome (under the lock) and log a change of state. True when it must be undone
        because the keeper closed meanwhile."""
        if self.closed:
            return state == "held"
        was_held = self.held
        self.held = state == "held"
        self._report(_outcome_word(state, was_held), quiet_refusal)
        return False

    def acquire(self):
        """Take the claim: held, refused (another holder; this receiver must not run) or failed (klatch trouble)."""
        state = self._claim()
        with self.lock:
            undo = self._settle(state, quiet_refusal=True)
            self.last = self.clock()
            self.due = self.last + self.interval
        if undo:
            self._release()
        return state

    def _start_tick(self):
        """Under the lock: True (and the next due time set) when a renewal is due or the clock went back."""
        with self.lock:
            now = self.clock()
            if self.closed or (self.last <= now < self.due):
                return False
            self.last, self.due = now, now + self.interval
            return True

    def tick(self):
        """Renew when the interval has passed (or the clock went back). A stall renews once, not in a burst. A refusal
        is retried once at once; refused again, another holder has the claim and `on_fatal` is called (the receiver
        stops: a second receiver must not run). True when it tried."""
        if not self._start_tick():
            return False
        state = self._claim()
        if state == "refused":
            state = self._claim()
        with self.lock:
            undo = self._settle(state)
        if undo:
            self._release()
        if state == "refused":
            self.on_fatal()
        return True

    def release(self):
        """Give the claim up on a clean stop, once; never when it is not ours. No renewal follows."""
        with self.lock:
            self.closed = True
            was, self.held = self.held, False
        if was:
            self._release()


def claim_clock():
    """The keeper's clock: wall time, not monotonic. A monotonic clock stops while the Mac sleeps, so the lease would
    lapse unrenewed after the wake (#1338, #1605)."""
    return time.time()


def _inside(path, root):
    return path == root or path.startswith(root + os.sep)


def claim_home_ok(env):
    """The klatch store the receiver talks to must be set and not the live one: never `~/.klatch`, and no path with a
    `.klatch` component, compared case-folded (APFS is case-insensitive) and after resolving symlinks."""
    home = env.get("KLATCH_HOME")
    if not home:
        return False
    real = os.path.realpath(home)
    live = os.path.realpath(os.path.expanduser("~/.klatch")).casefold()
    if _inside(real.casefold(), live):
        return False
    parts = os.path.abspath(home).split(os.sep) + real.split(os.sep)
    return ".klatch" not in [c.casefold() for c in parts]


IDENTITY_ENV = "GH_WATCH_IDENTITY_FILE"  # how a plist or unit hands the path to the receiver (it never reaches a child)
COORDINATOR_IDENTITY_ENV = "GH_WATCH_COORDINATOR_IDENTITY_FILE"  # the same, for the bundle only asked when it ends (#2864)


def _in_git_repo(real_path):
    """Whether any directory above the file holds a `.git` (a directory, or a file as in a worktree)."""
    here = os.path.dirname(real_path)
    while True:
        if os.path.lexists(os.path.join(here, ".git")):
            return True
        parent = os.path.dirname(here)
        if parent == here:
            return False
        here = parent


def check_identity_file(path):
    """None when `path` is a usable identity bundle file, else a fixed-text refusal (never containing the path, which is
    kept out of every log). Usable: an absolute path with no control character, a regular file (not a symlink), mode
    exactly 0600, owned by this user, outside any git repository and not under ~/.claude (where an agent could read
    it). The content is never read here."""
    if not path or not os.path.isabs(path) or any(ord(c) < 32 or ord(c) == 127 for c in path):
        return "the identity file must be an absolute path without control characters"
    try:
        st = os.lstat(path)
    except OSError as e:
        return "cannot read the identity file: %s" % e.strerror
    if stat.S_ISLNK(st.st_mode):
        return "the identity file is a symlink; give the real path"
    if not stat.S_ISREG(st.st_mode):
        return "the identity file is not a regular file"
    if stat.S_IMODE(st.st_mode) != 0o600:
        return "the identity file must be mode 0600; run: chmod 600 FILE"
    if st.st_uid != os.getuid():
        return "the identity file is not owned by this user"
    real = os.path.realpath(path)
    claude = os.path.realpath(os.path.expanduser("~/.claude")).casefold()
    if _inside(real.casefold(), claude) or ".claude" in [c.casefold() for c in real.split(os.sep)]:
        return "the identity file must not be under ~/.claude (an agent reads that tree)"
    if _in_git_repo(real):
        return "the identity file must be outside any git repository"
    return None


def holder_name(member, pid):
    """One holder name per receiver: the member name cut to 30 characters, then the pid (at most 40 in all; a klatch
    member name is 1 to 40 of A-Za-z0-9._-)."""
    return "%s.%d" % (member[:30], pid)
