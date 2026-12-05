"""Writes a record as one fixed-width line. crosskit/schema.py reads the line back, so the two files must describe the same
layout: the same fields, in the same order, with the same widths."""

# (field name, width in characters), in line order.
FIELDS = [("id", 4), ("tz", 4), ("locale", 6)]


def encode(record):
    """A record (a dict of short strings) as one line: each value padded on the right to its field's width."""
    out = []
    for name, width in FIELDS:
        value = str(record[name])
        if len(value) > width:
            raise ValueError("%s does not fit in %d characters" % (name, width))
        out.append(value.ljust(width))
    return "".join(out)
