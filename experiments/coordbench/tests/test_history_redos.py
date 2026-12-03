"""The git command patterns of history.py must not backtrack exponentially on a crafted command line (#2085, CodeQL
py/redos alerts 11, 12, 13), and must give exactly the answers the old regexes gave (a frozen copy is kept here)."""
import itertools
import os
import re
import time
import unittest

from helpers import BENCH
import history

# The old patterns, frozen: they are the specification the new code is compared with.
OLD_GIT_READ = r"(?:^|[;&|(\s])git\s+(?:-\S+\s+(?:\S+\s+)?)*(?:log|show|blame|shortlog|reflog)\b"
OLD_EDIT = r"(?:^|[;&|(\s])git\s+(?:-\S+\s+(?:\S+\s+)?)*(?:add|commit|apply|merge|push)\b"
OLD_COMMIT = r"(?:^|[;&|(\s])git\s+(?:-\S+\s+(?:\S+\s+)?)*commit\b"


def old_kind_is_read(cmd):
    return bool(re.search(OLD_GIT_READ, cmd))


def old_is_edit(cmd):
    return bool(re.search(OLD_EDIT, cmd))


def old_is_commit(cmd):
    return bool(re.search(OLD_COMMIT, cmd))


def new_is_read(cmd):
    return history._bash_kind(cmd, None) == "git_log"


def new_is_edit(cmd):
    return history.is_edit("Bash", {"command": cmd})


def new_is_commit(cmd):
    return history.is_commit("Bash", {"command": cmd})


PAIRS = (("read", old_kind_is_read, new_is_read), ("edit", old_is_edit, new_is_edit),
         ("commit", old_is_commit, new_is_commit))


def recorded_git_commands():
    """Every distinct `git ...` fragment in the coordbench tests, fixtures and recorded streams."""
    found = set()
    for sub in ("tests", "fixtures", "checks", "results", "results-docs"):
        for root, _, files in os.walk(os.path.join(BENCH, sub)):
            for f in files:
                try:
                    with open(os.path.join(root, f), encoding="utf-8") as fh:
                        text = fh.read()
                except (UnicodeDecodeError, OSError):
                    continue
                for m in re.finditer(r"git [^\"'\n\\]{0,80}", text):
                    found.add(m.group(0))
    return sorted(found)


def generated_commands():
    verbs = ["log", "show", "blame", "shortlog", "reflog", "add", "commit", "apply", "merge", "push", "status", "diff",
             "logx", "log-p", "commit-tree", "Log", "", "pull"]
    flags = ["", "-C /x", "-c a=b", "-p", "--no-pager", "-C", "-", "--", "-a -b", "-C x -p", "-C -p -q", "-! -!"]
    prefixes = ["", "cd r && ", "x;", "(", "echo hi | ", "xgit ", "a\tb ", "\n", "sudo ", "echo git "]
    suffixes = ["", " -n 3", ";", " x", "\nlog", " -m 'log it'"]
    out = []
    for p, fl, v, s in itertools.product(prefixes, flags, verbs, suffixes):
        out.append("%sgit %s %s%s" % (p, fl, v, s))
        out.append("%sgit  %s\t%s%s" % (p, fl, v, s))
        out.append("%sgit %s%s" % (p, fl, v))
    out += ["", "git", "git ", "git -", "git - log", "git -x", "git -x ", "git -x log", "git -x y log", "git -x y z log",
            "git -x -y log", "git -x -y -z log", "git -a b -c d e log", "git  log", "git log", "git -C x log",
            "git logé", "git log_", "git log.", "git -p log-", "git git log", "git -a git log", "git -a git -a log"]
    return out


class RegexEquivalence(unittest.TestCase):
    def check_all(self, cmds):
        n = 0
        for cmd in cmds:
            for name, old, new in PAIRS:
                self.assertEqual(old(cmd), new(cmd), "%s differs on %r" % (name, cmd))
                n += 1
        return n

    def test_recorded_commands(self):
        cmds = recorded_git_commands()
        self.assertGreater(len(cmds), 50)
        self.check_all(cmds)

    def test_generated_variants(self):
        cmds = generated_commands()
        self.assertGreater(len(cmds), 5000)
        self.check_all(cmds)

    def test_exhaustive_small_alphabet(self):
        toks = ["-", "-a", "log", "x", " ", "  ", "\t", ";"]
        cmds = ["git " + "".join(c) for n in range(1, 6) for c in itertools.product(toks, repeat=n)]
        cmds += ["x" + c for c in cmds[:200]]
        self.check_all(cmds)


class Adversarial(unittest.TestCase):
    BOUND = 2.0

    def timed(self, fn, cmd):
        t = time.monotonic()
        fn(cmd)
        return time.monotonic() - t

    def test_repeated_flags_without_a_verb(self):
        for tail in ("-! " * 50000, "-! -! " * 25000, "-x " * 50000, "- " * 50000):
            cmd = "git " + tail
            for name, _, new in PAIRS:
                self.assertLess(self.timed(new, cmd), self.BOUND, name)
                self.assertFalse(new(cmd), name)

    def test_repeated_git_words(self):
        for cmd in ("git -a " * 30000, "git -a git -a " * 15000, ";git -! " * 30000, "git " * 50000, " " * 100000 + "git"):
            for name, _, new in PAIRS:
                self.assertLess(self.timed(new, cmd), self.BOUND, name)

    def test_verb_after_a_long_flag_run_is_found(self):
        cmd = "git " + "-! " * 50000 + "log"
        self.assertLess(self.timed(new_is_read, cmd), self.BOUND)
        self.assertTrue(new_is_read(cmd))
        self.assertFalse(new_is_edit(cmd))
        self.assertTrue(new_is_commit("git " + "-! -! " * 25000 + "commit"))


if __name__ == "__main__":
    unittest.main()
