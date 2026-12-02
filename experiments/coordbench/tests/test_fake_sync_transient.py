"""The fake agent's `sync` step (#1539): a pull that fails for a reason that is not a merge conflict (origin busy, a ref
being updated by another agent's push) is retried like a lost push race, not taken for "stop here". Only a pull that
leaves unmerged paths, with no `resolve` asked, stops the agent as before. No git, no network: the commands are scripted."""
import argparse
import contextlib
import io
import unittest

import helpers  # noqa: F401  (puts the coordbench directory on the import path)
import fake_agent


class Scripted(fake_agent.Agent):
    """An agent whose commands answer from a list, and which records what it ran instead of printing a stream."""

    def __init__(self, pulls, unmerged=""):
        super().__init__(argparse.Namespace(name="a"))
        self.pulls = list(pulls)
        self.unmerged = unmerged
        self.ran = []

    def tool(self, name, inp, output):
        pass

    def run_cmd(self, argv, shown=None):
        self.ran.append(argv[:2])
        if argv[:2] == ["git", "pull"]:
            return self.pulls.pop(0) if self.pulls else (0, "")
        if argv[:2] == ["git", "diff"]:
            return 0, self.unmerged
        return 0, ""

    def pushes(self):
        return self.ran.count(["git", "push"])


def sync(agent, allow=True, **st):
    agent.plain_sync({"retries": 5, **st}, allow)


class TestSyncRetriesAPullThatFailedForNoConflict(unittest.TestCase):
    def test_a_pull_that_fails_without_a_conflict_is_tried_again_and_the_push_goes_out(self):
        a = Scripted([(1, "fatal: transient"), (1, "fatal: transient")])
        sync(a)
        self.assertEqual(a.pushes(), 1, "the agent gave up on a pull that was not a conflict")

    def test_a_conflicted_pull_with_no_resolve_still_stops_the_agent(self):
        a = Scripted([(1, "CONFLICT")], unmerged="TASKS.md\n")
        sync(a)
        self.assertEqual(a.pushes(), 0)

    def test_a_pull_that_never_works_is_not_waited_for_forever(self):
        a = Scripted([(1, "fatal: transient")] * 50)
        with self.assertRaises(SystemExit), contextlib.redirect_stdout(io.StringIO()):
            sync(a, allow=False, retries=3)
        self.assertEqual(a.pushes(), 0)


if __name__ == "__main__":
    unittest.main()
