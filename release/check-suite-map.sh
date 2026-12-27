#!/usr/bin/env bash
# Every tracked file has a line in release/suite-map.list (#3113), so a new directory cannot be skipped without a decision.
set -uo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
if ! out="$("$root/proto/scripts/gate-scope" --repo "$root" --unmapped)"; then
  echo "check-suite-map: no line in release/suite-map.list for:" >&2
  printf '%s\n' "$out" >&2
  exit 1
fi
