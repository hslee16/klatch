#!/usr/bin/env bash
# Run the cheap repository checks of release/cheap-checks.list (#2185), the one list the gate and CI share.
#   release/run-cheap-checks.sh          run every check from the repository root, keep going after a failure, name each
#                                        failed command at the end, exit 1 if any failed
#   release/run-cheap-checks.sh --list   print the commands, one per line (the gate runs each through its own watchdog)
# CHEAP_CHECKS_LIST overrides the list file (the tests use it).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/.." && pwd)"
list="${CHEAP_CHECKS_LIST:-$here/cheap-checks.list}"
# A list that is missing, unreadable or has no command is an error, never "all 0 passed" (#2889).
commands() {
  local out
  if ! out="$(awk '/^[[:space:]]*(#|$)/ { next } { print }' "$list")"; then
    echo "run-cheap-checks: cannot read the list $list" >&2; return 2
  fi
  if [ -z "$out" ]; then echo "run-cheap-checks: the list $list names no checks" >&2; return 2; fi
  printf '%s\n' "$out"
}
case "${1:-}" in
  --list) commands; exit $? ;;
  "") ;;
  *) echo "usage: run-cheap-checks.sh [--list]" >&2; exit 2 ;;
esac
cd "$root"
cmds="$(commands)" || exit 2
failed=()
n=0
while IFS= read -r line; do
  n=$((n + 1))
  echo "== $line"
  # a list line is a command and its arguments, split on spaces on purpose
  # shellcheck disable=SC2086
  if ! $line; then failed+=("$line"); fi
done <<< "$cmds"
if [ "${#failed[@]}" -gt 0 ]; then
  echo "run-cheap-checks: ${#failed[@]} of $n failed:" >&2
  printf '  %s\n' "${failed[@]}" >&2
  exit 1
fi
echo "run-cheap-checks: all $n passed"
