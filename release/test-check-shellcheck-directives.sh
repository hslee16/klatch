#!/usr/bin/env bash
# release/check-shellcheck-directives.sh flags a comment that starts with "shellcheck" but is not a directive (#2747).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-scd.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  ok  $1"; }
bad() { echo "FAIL  $1" >&2; fails=1; }
t() { # description, expected (ok|flag), line
  printf '#!/bin/sh\n%s\n' "$3" > "$work/f.sh"
  if "$here/check-shellcheck-directives.sh" "$work/f.sh" > /dev/null 2>&1; then r=ok; else r=flag; fi
  if [ "$r" = "$2" ]; then ok "$1"; else bad "$1 (got $r)"; fi
}
t "a plain comment" ok '# the shell lint runs on one list'
t "disable" ok '# shellcheck disable=SC2154,SC2034'
t "disable with a reason after" ok '# shellcheck disable=SC2016 # literal pattern'
t "source" ok '# shellcheck source=proto/scripts/lowload.sh'
t "shell" ok '# shellcheck shell=bash disable=SC2154'
t "enable" ok '#shellcheck enable=require-variable-braces'
t "external-sources" ok '# shellcheck external-sources=true'
t "indented directive" ok '    # shellcheck disable=SC2086'
t "prose starting with shellcheck" flag '# shellcheck runs on one list'
t "prose: shellcheck is" flag '# shellcheck is run by CI'
t "indented prose" flag '  # shellcheck passes here'
t "a bare shellcheck word" flag '# shellcheck'
t "prose after code is not a directive line" ok 'echo hi # shellcheck runs'
if "$here/check-shellcheck-directives.sh" > /dev/null 2>&1; then ok "the repository's own files are clean"; else bad "the repository has a prose shellcheck comment"; fi
exit "$fails"
