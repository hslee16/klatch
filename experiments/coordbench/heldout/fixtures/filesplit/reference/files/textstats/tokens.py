"""tokens: cutting text into pieces."""
import re

from .common import _normalize

_WORD = re.compile(r"[a-z0-9']+")
_SENTENCE_END = re.compile(r"(?<=[.!?])\s+")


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
