"""#1914: every test that needs a built binary skips, rather than errors, when the binary is missing (CI's clients job
builds klatch but not klatch-server, and a clean checkout builds neither)."""
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))


class SkipWithoutBinary(unittest.TestCase):
    def test_the_binary_tests_skip_when_no_binary_exists(self):
        env = dict(os.environ)
        for name in ("KLATCH_BIN", "KLATCH_SERVER_BIN", "KLATCH_ISSUE_BIN"):
            env[name] = os.path.join(HERE, "no-such-binary")
        out = subprocess.run(
            [sys.executable, "-W", "ignore", "-m", "unittest", "test_conformance", "test_request_deadline", "test_http"],
            cwd=HERE, env=env, capture_output=True, text=True, timeout=300,
        )
        self.assertEqual(out.returncode, 0, out.stderr[-2000:])
        self.assertIn("skipped=", out.stderr)
        self.assertNotIn("FileNotFoundError", out.stderr)


if __name__ == "__main__":
    unittest.main()
