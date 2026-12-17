"""Runs every gh-watch test (#1329). Run with: python3 -I proto/scripts/test_gh_watch.py

The tests are split by area (#1730), one file each, with the shared fixtures in gh_watch_testlib.py. This runner loads
them all, so `gh-watch selftest` and test-gh-watch.sh run the same set as before the split. A new area file must be
added to AREAS. Nothing here calls GitHub, creates a webhook or runs `gh`."""
import importlib
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))  # -I leaves the script dir off sys.path

AREAS = ("digest", "launcher", "receiver", "claim", "launchd", "feed", "feedoracle", "receiveroracle", "fixed", "identity", "expiry")


def load_tests(loader, tests, pattern):
    here = os.path.dirname(os.path.abspath(__file__))
    prefix = "test_gh_watch_"
    found = {f[len(prefix):-3] for f in os.listdir(here) if f.startswith(prefix) and f.endswith(".py")}
    if found != set(AREAS):  # an area file left out of AREAS would never run
        raise RuntimeError("AREAS %s does not match the test_gh_watch_*.py files %s" % (sorted(AREAS), sorted(found)))
    for area in AREAS:
        tests.addTests(loader.loadTestsFromModule(importlib.import_module("test_gh_watch_" + area)))
    return tests


if __name__ == "__main__":
    unittest.main(verbosity=1)
