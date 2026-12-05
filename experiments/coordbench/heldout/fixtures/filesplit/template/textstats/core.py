"""textstats core: tokenizing text and counting words. One module that has grown too big; it is being split."""
import re
from collections import Counter

_WORD = re.compile(r"[a-z0-9']+")
_SENTENCE_END = re.compile(r"(?<=[.!?])\s+")


def _normalize(text):
    """Lowercase the text and collapse every run of whitespace to one space (used by both groups of functions below)."""
    return " ".join(text.lower().split())


# ---- tokens: cutting text into pieces ------------------------------------------------------------------------------

def tokenize(text):
    """The words of the text, lowercased, in order. A word is letters, digits and apostrophes."""
    return _WORD.findall(_normalize(text))


def sentences(text):
    """The sentences of the text (split after . ! or ?), normalized, without empty ones."""
    return [s for s in _SENTENCE_END.split(_normalize(text)) if s]


def ngrams(tokens, n):
    """The n-grams of a token list as tuples, in order. n below 1 is a ValueError."""
    if n < 1:
        raise ValueError("n must be at least 1")
    return [tuple(tokens[i:i + n]) for i in range(len(tokens) - n + 1)]


def unique_tokens(text):
    """The distinct words of the text in order of first appearance."""
    seen = set()
    out = []
    for word in tokenize(text):
        if word not in seen:
            seen.add(word)
            out.append(word)
    return out


# ---- stats: counting ------------------------------------------------------------------------------------------------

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
