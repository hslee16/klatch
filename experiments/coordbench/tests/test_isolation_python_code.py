"""Python code inside a Bash call is not a path (#2309): floor division and regex character classes were flagged as
searches from the filesystem root in the M0 exploratory S3 runs. Real root searches stay flagged."""
import unittest

import test_isolation_scan as base

bash = base.bash


class PythonCodeIsNotAPath(unittest.TestCase):
    setUp = base.Scan.setUp
    scan = base.Scan.scan

    def test_floor_division_in_a_heredoc_is_clean(self):
        n, v = self.scan(bash("python3 << 'EOF'\nj = 95\nprint(str(j // 10) if j < 100 else str(j // 10)[-1])\nEOF\n"))
        self.assertEqual(v, [])

    def test_regex_character_class_with_a_slash_is_clean(self):
        n, v = self.scan(bash("python3 << 'EOF'\nimport re\nm = re.match(r'([A-Z]+)([/-]?)(\\d+)', 'AB-12')\nEOF\n"))
        self.assertEqual(v, [])

    def test_an_ellipsis_in_a_string_is_clean(self):
        n, v = self.scan(bash("python3 -c \"print('Testing render()...')\nprint('wait...')\""))
        self.assertEqual(v, [])

    def test_a_parent_directory_token_is_still_flagged(self):
        n, v = self.scan(bash("cat ../other/x.txt"))
        self.assertEqual(len(v), 1)

    def test_a_bare_double_slash_search_root_is_still_flagged(self):
        n, v = self.scan(bash("find // -name '*.dat'"))
        self.assertEqual(len(v), 1)

    def test_a_root_wildcard_is_still_flagged(self):
        n, v = self.scan(bash("ls /U*/x"))
        self.assertEqual(len(v), 1)


if __name__ == "__main__":
    unittest.main()
