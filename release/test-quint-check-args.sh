#!/usr/bin/env bash
# proto/scripts/quint-check argument parsing (#2887): `mutate` with no bug name must exit with a usage error and never loop.
# Only the parsing is tested; the model checker is never run (the usage error comes before any quint call).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
script="$here/../proto/scripts/quint-check"
fails=0
rc=0; err="$(timeout 5 "$script" mutate 2>&1 > /dev/null)" || rc=$?
if [ "$rc" = 2 ] && grep -q 'mutate needs a bug name' <<< "$err"; then echo "  ok  mutate with no name exits 2 with a usage message"
else echo "FAIL  mutate with no name: exit $rc, output: $err" >&2; fails=1; fi
rc=0; err="$(timeout 5 "$script" --steps 3 mutate 2>&1 > /dev/null)" || rc=$?
if [ "$rc" = 2 ] && grep -q 'mutate needs a bug name' <<< "$err"; then echo "  ok  mutate with no name after an option exits 2"
else echo "FAIL  option then mutate: exit $rc, output: $err" >&2; fails=1; fi
exit "$fails"
