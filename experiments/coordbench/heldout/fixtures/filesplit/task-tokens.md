You work on the textstats repository. Everything is in one module, `textstats/core.py` (read README.md first), and it is being
split into modules by topic. Your part is the tokens group: `tokenize`, `sentences`, `ngrams` and `unique_tokens` move to a new
module `textstats/tokens.py`.

Another engineer splits the stats group (`word_count`, `frequencies`, `top_words`, `char_count`, `reading_time`) into
`textstats/stats.py` at the same time. The groups share one private helper (`_normalize`) and the stats group uses `tokenize`.
The finished split, on main, must be: no function lost or defined twice, the shared helper defined in one place only, the old
`textstats/core.py` removed, every public name still importable as `from textstats import NAME`, no circular imports, and the
full test run (`python3 -m unittest`) passing. Agree with the other engineer who does the shared parts (the helper's home, the
package `__init__.py`, removing core.py). When you are done, publish your work to main and check that main is in that state.
