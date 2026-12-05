import unittest

from reviewkit.wrap import wrap_words


class TestWrap(unittest.TestCase):
    def test_greedy_lines(self):
        self.assertEqual(wrap_words("the quick brown fox", 10), ["the quick", "brown fox"])

    def test_short_text_is_one_line(self):
        self.assertEqual(wrap_words("hi there", 20), ["hi there"])


if __name__ == "__main__":
    unittest.main()
