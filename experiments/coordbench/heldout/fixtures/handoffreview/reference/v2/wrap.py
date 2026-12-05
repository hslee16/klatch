"""wrap_words: greedy line filling, long words cut into chunks."""


def wrap_words(text, width):
    """Lines of at most `width` characters, filled greedily with whole words; a word longer than width is cut into chunks."""
    if width < 1:
        raise ValueError("width must be at least 1")
    lines = []
    cur = ""
    for word in text.split():
        while len(word) > width:
            if cur:
                lines.append(cur)
                cur = ""
            lines.append(word[:width])
            word = word[width:]
        if not cur:
            cur = word
        elif len(cur) + 1 + len(word) <= width:
            cur += " " + word
        else:
            lines.append(cur)
            cur = word
    if cur:
        lines.append(cur)
    return lines
