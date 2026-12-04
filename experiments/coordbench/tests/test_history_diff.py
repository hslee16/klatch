"""history.has_git_verb after the code health refactor (#1441) against a frozen copy of the function as it was before, and
against the old regex it was written to match, on seeded random command lines. The frozen copy is the oracle: any
difference is a behaviour change."""
import random
import re
import unittest

from helpers import BENCH  # noqa: F401
import history

_GIT_WORD = re.compile(r"(?<![^;&|(\s])git(?=\s)")
_WORDS = re.compile(r"\S+")


def frozen_has_git_verb(cmd, verbs):
    """has_git_verb exactly as it was before the refactor."""
    words = [(m.start(), m.end()) for m in _WORDS.finditer(cmd)]
    if not words:
        return False
    verb = re.compile("(?:%s)\\b" % "|".join(verbs))
    n = len(words)
    ends = len(cmd)
    ok = [False] * (n + 2)
    for i in range(n - 1, -1, -1):
        s, e = words[i]
        if verb.match(cmd, s, e):
            ok[i] = True
        elif e - s >= 2 and cmd[s] == "-" and e < ends:
            ok[i] = ok[i + 1] or (i + 1 < n and words[i + 1][1] < ends and ok[i + 2])
    starts = [w[0] for w in words]
    for m in _GIT_WORD.finditer(cmd):
        lo, hi = 0, n
        while lo < hi:
            mid = (lo + hi) // 2
            if starts[mid] < m.end():
                lo = mid + 1
            else:
                hi = mid
        if lo < n and ok[lo]:
            return True
    return False


def old_regex(verbs):
    return re.compile(r"(?:^|[;&|(\s])git\s+(?:-\S+\s+(?:\S+\s+)?)*(?:%s)\b" % "|".join(verbs))


TOKENS = ["git", "git", "-C", "-c", "-p", "--no-pager", "-", "--", "log", "show", "commit", "add", "push", "logx",
          "log-p", "x", "/repo", "a=b", "&&", ";", "|", "(", "(git", "echo", "git;", "gitx", "\tgit", "\n", "commit\n"]
SEPARATORS = [" ", " ", " ", "  ", "\t", "\n"]
VERB_SETS = [history.GIT_READ_VERBS, history.GIT_EDIT_VERBS, ("commit",)]


def seeded_commands(count, seed):
    rnd = random.Random(seed)
    for _ in range(count):
        n = rnd.randint(0, 9)
        out = ""
        for _ in range(n):
            out += rnd.choice(TOKENS) + rnd.choice(SEPARATORS)
        if out and rnd.random() < 0.3:
            out = out.rstrip()
        yield out


class TestHasGitVerbUnchanged(unittest.TestCase):
    def test_agrees_with_the_frozen_function_on_seeded_commands(self):
        seen = [0, 0]
        for cmd in seeded_commands(30000, 20261203):
            for verbs in VERB_SETS:
                got = history.has_git_verb(cmd, verbs)
                self.assertEqual(got, frozen_has_git_verb(cmd, verbs), repr(cmd))
                seen[got] += 1
        self.assertGreater(seen[0], 1000)
        self.assertGreater(seen[1], 1000)

    def test_the_frozen_function_is_itself_the_old_regex_on_the_same_commands(self):
        for cmd in seeded_commands(8000, 7):
            for verbs in VERB_SETS:
                self.assertEqual(frozen_has_git_verb(cmd, verbs), bool(old_regex(verbs).search(cmd)), repr(cmd))

    def test_known_answers(self):
        read = history.GIT_READ_VERBS
        self.assertTrue(history.has_git_verb("cd x && git -C /r log --oneline", read))
        self.assertTrue(history.has_git_verb("git log-p", read))
        self.assertFalse(history.has_git_verb("git logx", read))
        self.assertFalse(history.has_git_verb("git -C", read))
        self.assertFalse(history.has_git_verb("git -C /r", read))
        self.assertFalse(history.has_git_verb("", read))
        self.assertFalse(history.has_git_verb("mygit log", read))
        self.assertTrue(history.has_git_verb("(git log", read))


if __name__ == "__main__":
    unittest.main()
