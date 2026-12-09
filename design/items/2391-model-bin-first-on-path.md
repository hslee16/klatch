model_bin names the klatch that the shell will actually run (#2391)

The bare `klatch` is kept only when the first executable `klatch` on PATH canonicalises to the running binary; an earlier different one, or a relative entry, makes the text carry the path. Not done: no check for shell aliases or functions.
