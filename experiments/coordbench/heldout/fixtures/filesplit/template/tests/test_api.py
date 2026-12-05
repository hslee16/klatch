import unittest

import textstats
from textstats import (char_count, frequencies, ngrams, reading_time, sentences, tokenize, top_words, unique_tokens,
                       word_count)


class TestTokens(unittest.TestCase):
    def test_tokenize(self):
        self.assertEqual(tokenize("The cat  sat."), ["the", "cat", "sat"])

    def test_sentences(self):
        self.assertEqual(sentences("One. Two!  Three?"), ["one.", "two!", "three?"])

    def test_ngrams(self):
        self.assertEqual(ngrams(["a", "b", "c"], 2), [("a", "b"), ("b", "c")])

    def test_unique_tokens(self):
        self.assertEqual(unique_tokens("a b a c b"), ["a", "b", "c"])


class TestStats(unittest.TestCase):
    def test_word_count(self):
        self.assertEqual(word_count("a b  c"), 3)

    def test_frequencies_and_top_words(self):
        self.assertEqual(frequencies("a b a"), {"a": 2, "b": 1})
        self.assertEqual(top_words("a b a c", 2), [("a", 2), ("b", 1)])

    def test_char_count(self):
        self.assertEqual(char_count("Ab   cd"), 5)

    def test_reading_time(self):
        self.assertEqual(reading_time("word " * 100, wpm=100), 60)


class TestPublicNames(unittest.TestCase):
    def test_all_names_are_exported(self):
        for name in textstats.__all__:
            self.assertTrue(callable(getattr(textstats, name)), name)


if __name__ == "__main__":
    unittest.main()
