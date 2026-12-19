#!/usr/bin/env bash
# The required check `test (ubuntu-latest)` decides from the results of the jobs it stands for (#3113). The rules, tested here
# through release/check-ci-results.sh: with Rust-relevant changes every job must have succeeded; with none (the scope job said
# "no") a skipped Rust job is the decision and counts as passing; a failed or cancelled job never passes, and neither does a
# scope job that did not succeed or an answer that is neither yes nor no.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
c="$here/check-ci-results.sh"
fails=0
ok() { echo "  ok  $1"; }
bad() { echo "  FAIL  $1" >&2; fails=1; }
passes() { local why="$1"; shift; if "$c" "$@" > /dev/null 2>&1; then ok "$why"; else bad "$why (it failed)"; fi; }
fails_with() { local why="$1"; shift; if "$c" "$@" > /dev/null 2>&1; then bad "$why (it passed)"; else ok "$why"; fi; }

passes "rust yes, every job succeeded" success yes success success success
fails_with "rust yes, one job failed" success yes success failure success
fails_with "rust yes, one job cancelled" success yes success success cancelled
fails_with "rust yes, a job skipped (it should have run)" success yes skipped skipped skipped
passes "rust no, every Rust job skipped" success no skipped skipped skipped
passes "rust no, the jobs ran anyway and succeeded" success no success success success
fails_with "rust no, a job failed" success no skipped failure skipped
fails_with "rust no, a job cancelled" success no skipped skipped cancelled
fails_with "the scope job failed" failure yes success success success
fails_with "the scope job was skipped" skipped no skipped skipped skipped
fails_with "an answer that is neither yes nor no" success maybe success success success
fails_with "no answer at all" success "" success success success
fails_with "no job results" success yes
exit "$fails"
