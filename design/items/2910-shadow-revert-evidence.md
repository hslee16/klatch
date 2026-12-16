The dry run takes a revert only from the integrator's own head branch (#2910; no schema change; 2026-12-16).
`integrator-shadow.py` reads a revert from a `gh-watch.log` line only when the whole rest of the line is the
integrator's fixed title `Revert PR #N (main went red)` followed by its head branch `(revert-N)` for the same N. A title
is text anyone can type, and so is a fork's branch name, so the watcher appends `from another repository` to the log line
(not to the posted words) of any head that is not a branch of this repository. The author login is not checked: the
integrator uses its machine's `gh` login, which the shadow does not know, and creating `revert-N` in this repository
already needs write access. This is evidence for the shadow run only; no merge path reads it.
