#!/usr/bin/env bash
# Run shellcheck on release/shellcheck.list, the one list of the gate and CI (#2747). It follows `source` lines (-x), so a variable
# assigned in a sourced test library (proto/scripts/integrator-testlib.sh) is known to the script that uses it.
#   release/run-shellcheck.sh          check every listed file; exit 1 on any finding
#   release/run-shellcheck.sh --list   print the expanded file list
# SHELLCHECK_LIST overrides the list file (tests).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/.." && pwd)"
list="${SHELLCHECK_LIST:-$here/shellcheck.list}"
cd "$root"
files=()
while IFS= read -r pat; do
  # a list line is a path or a glob, expanded on purpose
  # shellcheck disable=SC2206
  matches=($pat)
  for f in "${matches[@]}"; do
    [ -f "$f" ] || { echo "run-shellcheck: $pat names $f, which is not a file" >&2; exit 1; }
    files+=("$f")
  done
done < <(awk '/^[[:space:]]*(#|$)/ { next } { print }' "$list")
[ "${#files[@]}" -gt 0 ] || { echo "run-shellcheck: the list names no files" >&2; exit 1; }
if [ "${1:-}" = --list ]; then printf '%s\n' "${files[@]}"; exit 0; fi
exec shellcheck -x "${files[@]}"
