#!/usr/bin/env python3
"""The container reaper for Orchestrator.inc runs (#1936; SPEC section 14.2 and 14.3 step 6).

Polls `ao session ls --json`. A worker session that is finished (terminated, or `exited` for longer than a grace period, because
an agent that restarts shows `exited` for a moment) becomes a marker file named by klatch's rule for `klatch anchor reap`, and
`klatch anchor reap --dir DIR` then releases the claims anchored `ao:<session id>`. Every poll appends one JSON line (time,
worker count, live count, items finished, any error) that the driver reads for the wall clock and the worker count.

`anchor reap` needs the admin passphrase typed at a terminal, and #1267 (human decision, 2026-11-22) keeps unattended acts on a
person's own store human-run. This script never touches a person's store or passphrase: it works only on the run's own store
inside the run's container, sets a random passphrase for that store with the bench's pseudo-terminal admin seam
(experiments/coordbench/roles.py), keeps it in memory and never writes, prints or logs it, and refuses to start when the store,
the key directory or the marker directory is outside the run's root, when the store is the user's own `~/.klatch` (unless the
container's private HOME is declared), or when an identity file is in the environment. If the admin path cannot be built (klatch
refuses the terminal, the passphrase cannot be set) the reaper is dropped: claims wait for their lease, the log says so, and the
worker counts keep flowing.

Standard library only; POSIX.
    python3 -I reaper.py --root R --ao PATH --klatch PATH --done-dir D --log FILE [--interval S] [--grace S] [--once]
Exit codes: 0 done, 2 refused to start.
"""
import argparse
import json
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "coordbench"))
sys.path.insert(0, HERE)  # a copy of roles.py beside this file (inside a container) is found too
import roles  # noqa: E402  (the bench's pseudo-terminal admin seam)

SAFE = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-")


class Refused(Exception):
    """The reaper will not run against this store or environment."""


def anchor_file_name(item):
    """The file name klatch's `anchor reap` reads for `item`: characters outside letters, digits, dot and dash are written as
    `_` and two hex digits per byte (`mission/42` is `mission_2f42`)."""
    return "".join(c if c in SAFE else "".join("_%02x" % b for b in c.encode("utf-8")) for c in item)


def item_of(session):
    """The work item a session's claims are anchored to: `ao:<session id>`."""
    return "ao:" + session["id"]


class Tracker:
    """Which worker sessions have finished, each reported once."""

    def __init__(self, grace_s):
        self.grace_s = grace_s
        self._exited_since = {}
        self._reported = set()

    def _note_status(self, s, now):
        sid = s["id"]
        if s.get("status") == "exited":
            self._exited_since.setdefault(sid, now)
        else:
            self._exited_since.pop(sid, None)

    def _is_done(self, s, now):
        sid = s["id"]
        if s.get("isTerminated"):
            return True
        return sid in self._exited_since and now - self._exited_since[sid] >= self.grace_s

    def finished(self, sessions, now):
        out = []
        for s in sessions:
            if s.get("role", "worker") != "worker":
                continue
            item = item_of(s)
            self._note_status(s, now)
            if self._is_done(s, now) and item not in self._reported:
                self._reported.add(item)
                out.append(item)
        return out


def _inside(path, root):
    path, root = os.path.realpath(path), os.path.realpath(root)
    return os.path.commonpath([path, root]) == root


def _check_store(home, env, root, private_home):
    if not home:
        raise Refused("KLATCH_HOME is not set: the reaper acts only on a run's own store")
    if env.get("KLATCH_IDENTITY_FILE"):
        raise Refused("KLATCH_IDENTITY_FILE is set: admin acts are never taken as a worker")
    if not _inside(home, root):
        raise Refused("the store %s is outside the run root %s" % (home, root))
    key_dir = env.get("KLATCH_KEY_DIR")
    if key_dir and not _inside(key_dir, root):
        raise Refused("the key directory %s is outside the run root %s" % (key_dir, root))
    if not private_home and os.path.realpath(home) == os.path.realpath(os.path.expanduser("~/.klatch")):
        raise Refused("the store is the user's own ~/.klatch; inside a run's container pass --private-home")


def check_environment(root, env, done_dir, log, private_home):
    """Refuse (Refused) unless every place this script writes or acts on belongs to the run."""
    _check_store(env.get("KLATCH_HOME"), env, root, private_home)
    for what, path in (("marker directory", done_dir), ("log", log)):
        if not _inside(os.path.dirname(os.path.abspath(path)) if what == "log" else path, root):
            raise Refused("the %s %s is outside the run root %s" % (what, path, root))


class ReapSeam(roles.AdminSeam):
    """`klatch anchor reap` on the run's own store, typed the way a person does it. The passphrase is random, in memory only."""

    def ensure(self):
        if self._ready:
            return True, ""
        code, text = self._run(["admin", "init-passphrase"], [self._passphrase, self._passphrase])
        if code != 0:
            return False, "setting the run store's admin passphrase failed: %s" % roles._last_line(text)
        self._ready = True
        return True, ""

    def reap(self, done_dir):
        code, text = self._run(["anchor", "reap", "--dir", done_dir], [self._passphrase])
        return code == 0, "" if code == 0 else "klatch anchor reap failed: %s" % roles._last_line(text)


class Reaper:
    def __init__(self, root, ao, klatch, env, done_dir, log, grace_s=120, private_home=False):
        env = dict(env)
        check_environment(root, env, done_dir, log, private_home)
        self.root, self.ao, self.env, self.done_dir, self.log = root, ao, env, done_dir, log
        self.tracker = Tracker(grace_s)
        self.seam = ReapSeam(klatch, env, root)
        self.pending = set()
        self.dropped = False

    def _write(self, line):
        with open(self.log, "a", encoding="utf-8") as f:
            f.write(json.dumps(line, sort_keys=True) + "\n")

    def _ao_sessions(self):
        try:
            p = subprocess.run([self.ao, "session", "ls", "--json"], env=self.env, capture_output=True, text=True, timeout=30)
        except (OSError, subprocess.TimeoutExpired) as e:
            return None, "ao session ls failed: %s" % e
        if p.returncode != 0:
            return None, "ao session ls failed: %s" % ((p.stderr.strip().splitlines() or ["no output"])[0][:200])
        try:
            return json.loads(p.stdout)["data"], ""
        except (ValueError, KeyError, TypeError):
            return None, "ao session ls gave no readable JSON"

    def _mark_finished(self, items):
        os.makedirs(self.done_dir, mode=0o700, exist_ok=True)
        for item in items:
            open(os.path.join(self.done_dir, anchor_file_name(item)), "w").close()
            self.pending.add(item)

    def _reap_pending(self, out):
        ok, why = self.seam.ensure()
        if not ok:
            self.dropped = True
            out["event"] = "reaper dropped: %s; claims wait for their lease" % why
            return
        ok, why = self.seam.reap(self.done_dir)
        if ok:
            self.pending.clear()
        else:
            out["error"] = why.replace("klatch anchor reap failed", "reap failed")

    def poll_once(self, now):
        out = {"t": now}
        sessions, err = self._ao_sessions()
        if sessions is None:
            out.update(error=err, workers=None, live=None, finished=[])
            self._write(out)
            return out
        workers = [s for s in sessions if s.get("role", "worker") == "worker"]
        out["workers"] = len(workers)
        out["live"] = sum(1 for s in workers if not s.get("isTerminated") and s.get("status") != "exited")
        out["finished"] = self.tracker.finished(sessions, now)
        if out["finished"]:
            self._mark_finished(out["finished"])
        if self.pending and not self.dropped:
            self._reap_pending(out)
        self._write(out)
        return out

    def run(self, interval, duration=None, sleep=time.sleep, now=time.time):
        start = now()
        while True:
            self.poll_once(now())
            if duration is not None and now() - start >= duration:
                return
            sleep(interval)


def main(argv=None, env=None, now=time.time):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--root", required=True, help="the run's root directory; everything the reaper touches is inside it")
    ap.add_argument("--ao", required=True, help="absolute path of the ao command")
    ap.add_argument("--klatch", required=True, help="absolute path of the klatch binary")
    ap.add_argument("--done-dir", required=True)
    ap.add_argument("--log", required=True)
    ap.add_argument("--interval", type=float, default=5.0)
    ap.add_argument("--duration", type=float, default=None, help="stop after this many seconds (default: run until killed)")
    ap.add_argument("--grace", type=float, default=120.0, help="seconds a session may stay exited before it counts as finished")
    ap.add_argument("--private-home", action="store_true", help="HOME is the run's own (inside its container), so ~/.klatch is its store")
    ap.add_argument("--once", action="store_true")
    a = ap.parse_args(argv)
    try:
        r = Reaper(a.root, a.ao, a.klatch, dict(os.environ if env is None else env), a.done_dir, a.log, a.grace,
                   a.private_home)
    except Refused as e:
        print("reaper: refused: %s" % e, file=sys.stderr)
        return 2
    if a.once:
        r.poll_once(now())
    else:
        r.run(a.interval, a.duration, now=now)
    return 0


if __name__ == "__main__":
    sys.exit(main())
