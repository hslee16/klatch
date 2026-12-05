# crosskit

A fixed-width record format (standard library only). `crosskit/codec.py` writes a record as one line and `crosskit/schema.py`
reads it back. Each file lists the layout in `FIELDS`; the two lists must always be the same.

Run the tests with `python3 -m unittest discover -s tests -t .`.
