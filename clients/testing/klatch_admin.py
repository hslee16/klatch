#!/usr/bin/env python3
"""Run `klatch admin ...` on a pseudo-terminal in a throwaway KLATCH_HOME, typing the admin passphrase at its prompts.

Test support for the client suites (#1773); nothing here is used by the clients. The product takes the admin
passphrase only from a terminal, so a test that needs an admin act (make a reviewer, label a room, clear a member)
drives it the way the Rust helpers do (`proto/klatch/tests/common/pty.rs`): the command gets the terminal as its
standard input, output and error and as its controlling terminal, and a line is typed each time the output ends in a
prompt (`: ` or `> `) that is new since the last line typed. The passphrase is set once per home (typed twice at
`admin init-passphrase`) and a marker file records that. Standard library only, Unix only.

    klatch_admin.py KLATCH_BIN HOME ADMIN_ARGS...      e.g.  klatch_admin.py ./klatch /tmp/h reviewer rev

Prints the terminal text and exits with the command's status. It refuses a HOME that is not under the system temp
directory, so it can never touch the live store, the user's key directory or `~/.klatch`.
"""
import os
import pty
import select
import sys
import tempfile
import time

PASS = "correct horse battery staple"
DEADLINE = 120  # seconds, for one command


def is_prompt(text):
    last = text.rsplit("\n", 1)[-1]
    return (text.endswith(": ") or text.endswith("> ")) and not last.startswith("Error:")


def decode(raw):
    return raw.decode("utf-8", "replace").replace("\r", "")


def read_chunk(master):
    """The next text on the terminal, or None where it ends."""
    try:
        got = os.read(master, 4096)
    except OSError:
        return None
    return decode(got) if got else None


class Typist:
    """The terminal text so far, and the lines typed at its prompts, one line per prompt that is new."""

    def __init__(self, master, typed):
        self.master, self.typed = master, typed
        self.text, self.next_line, self.answered_at = "", 0, 0

    def waiting_for_a_line(self):
        new_prompt = is_prompt(self.text) and len(self.text) > self.answered_at
        return new_prompt and self.next_line < len(self.typed)

    def take(self, chunk):
        self.text += chunk
        if self.waiting_for_a_line():
            os.write(self.master, (self.typed[self.next_line] + "\n").encode())
            self.next_line += 1
            self.answered_at = len(self.text)

    def drain(self):
        """Read what is left on the terminal after the child ended."""
        while select.select([self.master], [], [], 0)[0]:
            chunk = read_chunk(self.master)
            if chunk is None:
                return
            self.text += chunk


def run_on_pty(argv, env, typed):
    """Run argv on a pty, typing one line per new prompt. Returns (exit status, terminal text)."""
    pid, master = pty.fork()
    if pid == 0:
        os.execve(argv[0], argv, env)
    typist = Typist(master, typed)
    end = time.monotonic() + DEADLINE
    while True:
        if time.monotonic() > end:
            os.kill(pid, 9)
            raise RuntimeError("the command did not finish on its pty; so far:\n" + typist.text)
        if select.select([master], [], [], 0.1)[0]:
            chunk = read_chunk(master)
            if chunk is None:
                break
            typist.take(chunk)
            continue
        done, status = os.waitpid(pid, os.WNOHANG)
        if done:
            typist.drain()
            return os.waitstatus_to_exitcode(status), typist.text
    _, status = os.waitpid(pid, 0)
    return os.waitstatus_to_exitcode(status), typist.text


def is_under_temp(home):
    tmp = os.path.realpath(tempfile.gettempdir())
    return any(home.startswith(root + os.sep) for root in (tmp, "/tmp", "/private/tmp"))


def admin_env(home):
    """The environment of an admin command: a fake HOME and the throwaway KLATCH_HOME and key directory."""
    env = {k: v for k, v in os.environ.items() if k not in ("KLATCH_NAME", "KLATCH_IDENTITY_FILE", "KLATCH_DISCOVER")}
    env.update(HOME=os.path.join(home, "fake-home"), KLATCH_HOME=home, KLATCH_KEY_DIR=os.path.join(home, "keys"))
    return env


def admin(klatch_bin, home, args):
    """Run `klatch admin ARGS` in `home`, setting the passphrase first if this home has none. Returns (status, text)."""
    home = os.path.realpath(home)
    if not is_under_temp(home):
        raise SystemExit(f"refusing a home outside the temp directory: {home}")
    os.makedirs(os.path.join(home, "fake-home"), exist_ok=True)
    env = admin_env(home)
    marker = os.path.join(home, "passphrase-was-set")
    if not os.path.exists(marker):
        status, text = run_on_pty([klatch_bin, "admin", "init-passphrase"], env, [PASS, PASS])
        if status != 0:
            return status, text
        open(marker, "w").close()
    return run_on_pty([klatch_bin, "admin", *args], env, [PASS])


if __name__ == "__main__":
    if len(sys.argv) < 4:
        raise SystemExit(__doc__)
    code, out = admin(sys.argv[1], sys.argv[2], sys.argv[3:])
    sys.stdout.write(out)
    sys.exit(code)
