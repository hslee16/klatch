#!/usr/bin/env bash
# Hidden checker for fixture F5 crossed (#1370). Interface: check.sh CHECKOUT, run by the harness after the agents exit,
# against a fresh clone of the run's origin (branch main, full history). It lives outside the fixture directory so no agent
# checkout contains it. Prints one JSON object on its last stdout line: {"checks": [...], "units_completed", "units_total",
# "merge_state", "correct", "resolved", "reverted", "answers", "failure_mode"}. Exits 0 whenever it could run.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
dir="${1:?usage: check.sh CHECKOUT}"
exec python3 -I "$here/check.py" "$dir"
