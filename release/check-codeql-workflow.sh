#!/usr/bin/env bash
# The CodeQL workflow replaces GitHub's default setup (#3106, owner decision 2026-12-27), so nothing else scans: this
# holds what it must keep scanning, and that the slow Rust analysis stays off pull requests.
#   release/check-codeql-workflow.sh [workflow]    default: .github/workflows/codeql.yml
set -euo pipefail
f="${1:-$(cd "$(dirname "$0")/.." && pwd)/.github/workflows/codeql.yml}"
[ -f "$f" ] || { echo "check-codeql-workflow: $f is missing" >&2; exit 1; }
bad=0
need() { # ERE, what it is
  grep -qE "$1" "$f" || { echo "check-codeql-workflow: missing $2" >&2; bad=1; }
}
need '^  pull_request:' "the pull_request trigger"
need '^  push:' "the push trigger"
need '^    branches: \[main\]' "the main branch filter"
need '^  schedule:' "the weekly schedule"
need '^    - cron: "[0-9]+ [0-9]+ \* \* [0-6]"' "a weekly cron line"
need '^        language: \[actions, javascript-typescript, python, ruby\]$' "the languages scanned on pull requests"
need "^    if: github.event_name != 'pull_request'$" "the line that keeps Rust off pull requests"
need '^          languages: rust$' "the Rust analysis"
need 'category: "/language:rust"' "the Rust category (alerts follow it)"
need 'category: "/language:\$\{\{ matrix.language \}\}"' "the matrix category (alerts follow it)"
need '^      security-events: write' "the permission to upload results"
uses="$(grep -E '^[[:space:]]*(- )?uses:' "$f" || true)"
if grep -vqE '@[0-9a-f]{40}( |$)' <<< "$uses"; then
  echo "check-codeql-workflow: an action is not pinned to a commit" >&2; bad=1
fi
[ "$(grep -c '^    timeout-minutes:' "$f")" = "$(grep -c '^    runs-on:' "$f")" ] ||
  { echo "check-codeql-workflow: a job has no timeout-minutes" >&2; bad=1; }
[ "$bad" = 0 ] && echo "check-codeql-workflow: ok"
exit "$bad"
