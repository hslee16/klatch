"""stats: counting."""
from collections import Counter

from .common import _normalize
from .tokens import tokenize


def word_count(text):
    """How many words the text has."""
    return len(tokenize(text))


def frequencies(text):
    """A dict of word to the number of times it appears."""
    return dict(Counter(tokenize(text)))


def top_words(text, k=3):
    """The k most frequent words as (word, count) pairs, most frequent first, ties in alphabetical order."""
    freq = frequencies(text)
    return sorted(freq.items(), key=lambda kv: (-kv[1], kv[0]))[:k]


def char_count(text):
    """The length of the normalized text (lowercased, whitespace collapsed to single spaces)."""
    return len(_normalize(text))


def reading_time(text, wpm=200):
    """Seconds to read the text at wpm words a minute. wpm below 1 is a ValueError."""
    if wpm < 1:
        raise ValueError("wpm must be at least 1")
    return word_count(text) / wpm * 60
