# textstats

Small text helpers: split text into tokens and sentences, count words. Everything lives in one module, `textstats/core.py`,
and the package re-exports it. The public API is `from textstats import NAME` (see `textstats/__init__.py`); callers use
nothing else. Run the tests with `python3 -m unittest`.
