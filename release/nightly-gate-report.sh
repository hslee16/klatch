#!/usr/bin/env bash
# Report the result of the nightly gate run on main (#2747), through ONE tracking issue found by its fixed title:
#   release/nightly-gate-report.sh fail GATE_LOG   open the issue, or comment on the open one (the failing step and the run URL)
#   release/nightly-gate-report.sh pass             comment on the open issue that main passes again, and close it
# Needs GH_REPO (owner/name), RUN_URL and a gh that is signed in (GH_TOKEN); gh api REST only, no GraphQL. The comment holds the
# step name taken from the gate's "FAILED at step N: NAME" line and the run URL, never the log itself (a log can hold a secret).
set -euo pipefail
title='Nightly gate failed on main'
mode="${1:-}"
: "${GH_REPO:?GH_REPO must be owner/name}"
: "${RUN_URL:?RUN_URL must be the URL of the run}"

# the number of the open tracking issue, or nothing (a pull request has the same list; skip it)
open_issue() {
  gh api "repos/$GH_REPO/issues?state=open&per_page=100" --paginate \
    --jq "[.[] | select(.title == \"$title\" and (has(\"pull_request\") | not))][0].number // empty" 2> /dev/null | sed -n 1p || true
}

case "$mode" in
  fail)
    log="${2:?usage: nightly-gate-report.sh fail GATE_LOG}"
    step="$(sed -n 's/^FAILED at step \([0-9]*\): \(.*\)$/step \1, \2/p' "$log" 2> /dev/null | sed -n 1p || true)"
    [ -n "$step" ] || step="unknown step (the gate printed no FAILED line; see the run)"
    body="The nightly gate failed on main at $step.

Run: $RUN_URL

The full output is in the run log. Reproduce with proto/scripts/gate on a clean checkout of main."
    n="$(open_issue)"
    if [ -n "$n" ]; then
      gh api -X POST "repos/$GH_REPO/issues/$n/comments" -f body="$body" > /dev/null
      echo "commented on #$n"
    else
      gh api -X POST "repos/$GH_REPO/issues" -f title="$title" -f body="$body

This issue is kept by the nightly workflow (.github/workflows/nightly-gate.yml, #2747): it comments here while main stays red and closes the issue when the gate passes again." > /dev/null
      echo "opened the tracking issue"
    fi
    ;;
  pass)
    n="$(open_issue)"
    if [ -n "$n" ]; then
      gh api -X POST "repos/$GH_REPO/issues/$n/comments" -f body="The nightly gate passes on main again. Run: $RUN_URL" > /dev/null
      gh api -X PATCH "repos/$GH_REPO/issues/$n" -f state=closed > /dev/null
      echo "closed #$n"
    else
      echo "gate passes; no open tracking issue"
    fi
    ;;
  *)
    echo "usage: nightly-gate-report.sh fail GATE_LOG | pass" >&2
    exit 2
    ;;
esac
