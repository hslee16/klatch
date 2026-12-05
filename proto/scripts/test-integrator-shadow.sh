#!/usr/bin/env bash
# Runs the integrator dry-run tests (#1412). Python only, a fake klatch, no network, no gh, no git.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
out="$(python3 -I "$here/test_integrator_shadow.py" 2>&1)"; rc=$?
if [ "$rc" -eq 0 ]; then echo "  ok    integrator dry-run tests ($(printf '%s\n' "$out" | grep '^Ran '))"; else printf '%s\n' "$out" | tail -40; echo "  FAIL  integrator dry-run tests"; fi
exit "$rc"
