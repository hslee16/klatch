"""No child of an experiment harness outlives it (#2941). A kill -9 of the harness runs none of its cleanup, so every child
that could run on is given the repository's guard (proto/klatch/tests/common/orphan-guard.sh, #2939): a shell in a group of
its own that kills the target when this process is gone, and ends by itself when the target does."""
import atexit
import os
import shlex
import subprocess

_SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), os.pardir, "proto", "klatch", "tests", "common",
                       "orphan-guard.sh")
WEEK = 7 * 86400  # the bound of last resort; a live harness keeps its own, shorter, limits
_guards = []


def guard(target, secs=WEEK):
    """Kill -9 target (a pid, or a process group as a negative number) when this process is gone or after secs."""
    _guards[:] = [g for g in _guards if g.poll() is None]  # reap the ones that have ended
    _guards.append(subprocess.Popen(["/bin/sh", _SCRIPT, str(os.getpid()), str(target), str(int(secs))],
                                    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                    env={"PATH": "/usr/bin:/bin"}, start_new_session=True))


@atexit.register
def _reap():
    """A guard whose target has ended is about to end too; wait for it, so that none is left unreaped."""
    for g in _guards:
        try:
            g.wait(timeout=1)
        except subprocess.TimeoutExpired:
            pass  # its target still runs: the guard kills it once this process is gone


def tmux_pane(new_session, cmd, flag):
    """Start cmd in a tmux pane and guard its group. The pane is the tmux server's child, not ours, so it holds cmd back
    until the guard is there (the file flag), and ends if we are gone first (#3436). new_session(held) runs tmux
    new-session with the pane command held and returns the pane's pid."""
    held = (f"until [ -e {shlex.quote(flag)} ]; do kill -0 {os.getpid()} 2>/dev/null || exit; sleep 0.05; done; "
            f"exec {cmd}")
    guard(-int(new_session(held)))
    open(flag, "w").close()


def run(argv, timeout=None, **kw):
    """subprocess.run for a long-running child: the same, and the child is guarded."""
    with subprocess.Popen(argv, **kw) as p:
        try:
            guard(p.pid)
            out, err = p.communicate(timeout=timeout)
        except BaseException:
            p.kill()
            raise
    return subprocess.CompletedProcess(argv, p.returncode, out, err)
