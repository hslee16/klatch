`klatch init --channel` now refuses, writing nothing, when `klatch-server` is not beside `klatch`, instead of adding an
entry that cannot start. `klatch doctor` says when the program a klatch channel entry names does not exist (it sees the
entry `claude mcp get klatch` returns in the directory it runs in, nothing else) (#3495).
