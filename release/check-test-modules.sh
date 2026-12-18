#!/usr/bin/env bash
# Integration test files grouped into one binary run only when its main.rs names them (#2945): cargo compiles
# `tests/GROUP/main.rs` and what it declares, so a file added beside it without a `mod` line would silently never run.
# A crate with `autotests = false` names its targets: there every `tests/*.rs` must be one [[test]] target or one
# `#[path = "../NAME.rs"]` module of a root in `tests/groups`, and every root must be a target.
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
err() { echo "check-test-modules: $*" >&2; errs=1; }

# how often the target list runs `tests/NAME.rs`: as a target itself, and as a module of a target under tests/groups
times_run() { # crate, targets, name
  local n root
  n="$(grep -cxF -- "tests/$3.rs" <<< "$2" || true)"
  while IFS= read -r root; do
    case "$root" in tests/groups/*) ;; *) continue ;; esac
    if [ -f "$1/$root" ]; then n=$((n + $(grep -cxF -- "#[path = \"../$3.rs\"]" "$1/$root" || true))); fi
  done <<< "$2"
  echo "$n"
}

check_listed_targets() { # crate
  local targets f name n crate="${1#"$root"/}"
  targets="$(awk -F'"' '/^path = "tests\// { print $2 }' "$1/Cargo.toml")"
  for f in "$1"/tests/*.rs; do
    [ -e "$f" ] || continue
    name="$(basename "$f" .rs)"
    n="$(times_run "$1" "$targets" "$name")"
    if [ "$n" -eq 0 ]; then err "$crate/tests/$name.rs is not run: add it to a root in $crate/tests/groups, or as a [[test]]"; fi
    if [ "$n" -gt 1 ]; then err "$crate/tests/$name.rs runs $n times: keep one mod line or one [[test]]"; fi
  done
  for f in "$1"/tests/groups/*.rs; do
    [ -e "$f" ] || continue
    name="tests/groups/$(basename "$f")"
    grep -qxF -- "$name" <<< "$targets" || err "$crate/$name has no [[test]] in $crate/Cargo.toml"
  done
}

for manifest in "$root"/proto/*/Cargo.toml; do
  if [ -e "$manifest" ] && grep -q '^autotests = false' "$manifest"; then check_listed_targets "${manifest%/Cargo.toml}"; fi
done
[ "$errs" -eq 0 ] || exit 1
echo "check-test-modules: ok"
