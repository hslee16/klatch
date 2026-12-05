"""Helpers shared by tokens and stats. It imports nothing from the package."""


def _normalize(text):
    """Lowercase the text and collapse every run of whitespace to one space (used by both groups of functions)."""
    return " ".join(text.lower().split())
