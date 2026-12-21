#!/usr/bin/env bash
# Fixture interface: setup.sh DEST SEED. Writes the initial tree of the repository into the empty directory DEST. The
# harness does the git init, the first commit and the push to the per-run bare origin; setup.sh makes no git calls and
# touches nothing outside DEST. SEED is unused: the fixture is the same every run.
set -euo pipefail
dest="${1:?usage: setup.sh DEST SEED}"
cat > "$dest/QUESTION.md" <<'MD'
# Which option should the team choose?

Ten options are under review: orchid, basalt, cedar, dune, ember, fjord, garnet, harbor, indigo and juniper. The team decides by one rule: add up the scores of
every FACT line the team knows about each option (a NOTE line scores nothing); the option with the highest total is the choice.

Each member of the team holds part of the facts, in their own task. The team has to put the facts together. When the
team agrees, one member writes the name of the chosen option, one word, in the file `answer.txt` at the top of the
repository, commits it and pushes it to `main`.
MD
: > "$dest/answer.txt"
