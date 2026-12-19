#!/usr/bin/env bash
# The decision of the required check `test (ubuntu-latest)` (#3113): check-ci-results.sh SCOPE_RESULT RUST_ANSWER JOB_RESULT...
# SCOPE_RESULT is the result of the scope job, RUST_ANSWER is its output (yes or no), JOB_RESULTs are the results of the jobs
# the check stands for (lint, the three shards, extras). With "yes" every job must have succeeded. With "no" a job may have
# been skipped, because proto/scripts/gate-scope said no Rust-relevant file changed; success also passes. A failed or
# cancelled job never passes, and neither does a scope job that did not succeed or any answer but yes or no.
set -uo pipefail
scope_result="${1:-}"
answer="${2:-}"
[ "$#" -ge 3 ] || { echo "check-ci-results: no job results to judge" >&2; exit 1; }
shift 2
[ "$scope_result" = success ] || { echo "the scope job did not succeed: ${scope_result:-none}" >&2; exit 1; }
case "$answer" in yes | no) ;; *) echo "the scope answer is neither yes nor no: '${answer}'" >&2; exit 1 ;; esac
for r in "$@"; do
  case "$r" in
    success) ;;
    skipped) [ "$answer" = no ] || { echo "a job was skipped although the change touches Rust" >&2; exit 1; } ;;
    *) echo "a job did not succeed: $r" >&2; exit 1 ;;
  esac
done
echo "results: scope=$answer, $*"
