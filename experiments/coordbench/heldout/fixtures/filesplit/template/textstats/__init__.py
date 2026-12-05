"""textstats: tokenizing and counting words."""
from .core import (char_count, frequencies, ngrams, reading_time, sentences, tokenize, top_words, unique_tokens,
                   word_count)

__all__ = ["tokenize", "sentences", "ngrams", "unique_tokens", "word_count", "frequencies", "top_words", "char_count",
           "reading_time"]
