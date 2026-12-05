"""Reads a fixed-width line written by crosskit/codec.py back into a record. The layout below must match the one in
crosskit/codec.py: the same fields, in the same order, with the same widths."""

# (field name, width in characters), in line order.
FIELDS = [("id", 4), ("tz", 4), ("locale", 6)]


def decode(line):
    """One line as a record (a dict of strings, trailing padding removed)."""
    record, pos = {}, 0
    for name, width in FIELDS:
        record[name] = line[pos:pos + width].rstrip()
        pos += width
    if line[pos:].strip():
        raise ValueError("text after the last field: %r" % line[pos:])
    return record
