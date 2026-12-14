#!/usr/bin/env bash
# A comment that starts with the word "shellcheck" is read by shellcheck as a directive, and one it cannot parse is an error
# (SC1073/SC1072; "# shellcheck runs on ..." broke CI that way, #2747). This fails on a comment line whose first word after
# `#` is shellcheck and whose next word is not a real directive keyword: source, disable, enable, shell, external-sources,
# cache-ok. Reword the comment ("the shell lint ..."). Files: the argument paths, else every file of release/shellcheck.list.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
if [ "$#" -gt 0 ]; then files=("$@"); else mapfile -t files < <("$here/run-shellcheck.sh" --list | sed "s#^#$here/../#"); fi
bad=0
for f in "${files[@]}"; do
  out="$(grep -nE '^[[:space:]]*#[[:space:]]*shellcheck([[:space:]]|$)' "$f" | grep -vE '#[[:space:]]*shellcheck[[:space:]]+(source|disable|enable|shell|external-sources|cache-ok)=?([[:space:]]|[A-Za-z0-9_/.,-]|$)' || true)"
  if [ -n "$out" ]; then printf '%s\n' "$out" | sed "s#^#$f:#" >&2; bad=1; fi
done
if [ "$bad" -ne 0 ]; then echo "check-shellcheck-directives: the comments above start with 'shellcheck' but are not a directive; reword them" >&2; exit 1; fi
echo "check-shellcheck-directives: ok"
