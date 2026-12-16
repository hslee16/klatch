#!/usr/bin/env bash
# Integration test files grouped into one binary run only when its main.rs names them (#2945): cargo compiles
# `tests/GROUP/main.rs` and what it declares, so a file added beside it without a `mod` line would silently never run.
#   release/check-test-modules.sh [root]    default root: the repository this script is in
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "${1:-$here/..}" && pwd)"
errs=0
for main in "$root"/proto/*/tests/*/main.rs; do
  [ -e "$main" ] || continue
  dir="${main%/main.rs}"
  for f in "$dir"/*.rs; do
    name="$(basename "$f" .rs)"
    [ "$name" = main ] && continue
    if ! grep -qE "^mod ${name};" "$main"; then
      echo "check-test-modules: ${f#"$root"/} is not run: add 'mod ${name};' to ${main#"$root"/}" >&2
      errs=1
    fi
  done
done
[ "$errs" -eq 0 ] || exit 1
echo "check-test-modules: ok"
