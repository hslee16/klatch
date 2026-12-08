"""Wait for a server the tests started to say it is listening (#1554, a recurrence of #1173).

The ready signal is a complete line the server prints on stderr once its socket is bound. The wait ends on whichever
comes first: the line, the server's exit (reported at once, with its exit status and everything it said, not after the
deadline), or the deadline (generous, because a loaded machine can take many seconds to start a process). On every
failure the server is killed and reaped, so a test that cannot start its server leaves no process behind.
"""
import os
import re
import tempfile
import time

DEADLINE_S = 60.0  # an upper bound for a loaded machine, never a pause: a server that is up ends the wait at once
POLL_S = 0.02
_AS_WRITTEN = {"encoding": "utf-8", "errors": "replace"}  # the server writes UTF-8, not the locale's encoding (#2417)


def open_log(path=None):
    """The readable file a server's stderr goes to, opened for append (#1554).

    A child given an ordinary read-write file shares its file offset with this process. Every poll of `await_line` seeks
    to 0 to read, so a line the server wrote in the moment between that seek and the read landed at offset 0 and
    overwrote what was there, the ready line included: the line was lost and the wait ran to its deadline. With O_APPEND
    each of the server's writes goes to the end whatever the offset, so a reader's seek can never move one. `path` None
    gives an anonymous file (gone as soon as it is closed)."""
    if path is not None:
        return open(path, "a+", **_AS_WRITTEN)
    fd, name = tempfile.mkstemp(prefix="klatch-err-")
    os.close(fd)
    log = open(name, "a+", **_AS_WRITTEN)  # reopened by name so the descriptor carries O_APPEND
    os.unlink(name)
    return log


def _said(log):
    log.seek(0)
    return log.read()


def await_line(proc, log, pattern, what, deadline_s=DEADLINE_S):
    """The match of `pattern` (a regex that must match a whole line, newline included) in what `proc` wrote to `log`.

    `log` is the readable, seekable file the server's stderr goes to. Raises RuntimeError naming `what`, the exit status
    or the deadline, and the server's stderr."""
    rx = re.compile(pattern)
    until = time.monotonic() + deadline_s
    while True:
        text = _said(log)
        m = rx.search(text)
        if m:
            return m
        status = proc.poll()
        if status is not None:
            # it may have printed the line just before it exited; one more look settles that
            text = _said(log)
            m = rx.search(text)
            if m:
                return m
            raise RuntimeError("%s never listened: it exited with status %s; its stderr was:\n%s" % (what, status, text))
        if time.monotonic() >= until:
            proc.kill()
            proc.wait()
            raise RuntimeError(
                "%s never listened within %.0f s (it was still running and was killed); its stderr was:\n%s"
                % (what, deadline_s, text)
            )
        time.sleep(POLL_S)
