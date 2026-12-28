#!/usr/bin/env bash
# check-codeql-workflow.sh passes on the repository's workflow and fails when a part it holds is gone (#3106).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
real="$here/../.github/workflows/codeql.yml"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fail() { echo "test-check-codeql-workflow: $1" >&2; exit 1; }
"$here/check-codeql-workflow.sh" "$real" > /dev/null || fail "the repository's workflow does not pass"
"$here/check-codeql-workflow.sh" "$tmp/none.yml" > /dev/null 2>&1 && fail "a missing workflow passed"
for edit in '/^  pull_request:/d' '/^  schedule:/d' "/github.event_name != 'pull_request'/d" 's/python, ruby/python/' \
  's/init@[0-9a-f]*/init@v4/' '/timeout-minutes/d' '/security-events/d'; do
  sed -e "$edit" "$real" > "$tmp/w.yml"
  "$here/check-codeql-workflow.sh" "$tmp/w.yml" > /dev/null 2>&1 && fail "passed after: $edit"
done
echo "test-check-codeql-workflow: ok"
