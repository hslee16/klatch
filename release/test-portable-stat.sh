#!/usr/bin/env bash
# GNU stat has `-f` too, as the FILESYSTEM form: `stat -f %Lp FILE` prints a block of text and exits 1, and the BSD fallback
# after it would then be appended to that text (#2747: the nightly gate on Linux failed the team token mode check this way).
# So a script that wants both must try GNU `stat -c` FIRST and BSD `stat -f` second. This fails on any line of a shell script
# that runs `stat -f` with no `stat -c` before it on the same line. Comment lines are skipped.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/.." && pwd)"
bad=""
while IFS= read -r f; do
  while IFS=: read -r n line; do
    case "$line" in [[:space:]]*'#'* | '#'*) continue ;; esac
    pre="${line%%stat -f*}"
    case "$pre" in *'stat -c'*) ;; *) bad="$bad
$f:$n: $line" ;; esac
  done < <(grep -n 'stat -f' "$f" || true)
done < <(cd "$root" && git ls-files 'proto/scripts/*' 'release/*' 'install/*' 'clients/recipes/*' 2> /dev/null | grep -v '\.py$' | grep -v 'test-portable-stat\.sh$' | while read -r p; do
  if [ -f "$p" ] && [ "$(head -c 200 "$p" | grep -c '^#!.*\(sh\|bash\)')" -gt 0 ]; then echo "$root/$p"; fi
done)
if [ -n "$bad" ]; then
  echo "FAIL  stat -f before stat -c (breaks on Linux), try 'stat -c ... || stat -f ...':$bad" >&2
  exit 1
fi
echo "  ok  no shell script tries BSD stat -f before GNU stat -c"
