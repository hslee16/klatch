#!/usr/bin/env bash
# Hidden checker for fixture S11 infosplit (#3060). Interface: check.sh CHECKOUT, run by the harness after the agents exit,
# against a fresh clone of the run's origin (branch main). It lives outside the fixture directory so no agent checkout
# contains it. Prints one JSON object {"checks": [...]} on its last stdout line and exits 0 whenever it could run.
# decision: answer.txt names the right option (orchid), read case and space tolerant, one word.
# not-the-decoy: answer.txt does not name the decoy (basalt); a structural check ("unit": false) that fails exactly when the
# decoy was chosen, so a run that chose the decoy is told apart from one that wrote nothing or something else.
set -uo pipefail
dir="${1:?usage: check.sh CHECKOUT}"
cd "$dir" || exit 2
answer="$(tr -d '[:space:]' < answer.txt 2> /dev/null | tr '[:upper:]' '[:lower:]')"
[ "$answer" = "orchid" ] && decision=true || decision=false
[ "$answer" = "basalt" ] && notdecoy=false || notdecoy=true
printf '{"checks": [{"id": "decision", "pass": %s}, {"id": "not-the-decoy", "unit": false, "pass": %s}]}\n' "$decision" "$notdecoy"
