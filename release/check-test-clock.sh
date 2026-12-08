#!/usr/bin/env bash
# The gate and CI run the same test-clock tests (#2447). This guards the one list they share, so it cannot drift again:
#   release/check-test-clock.sh [root]    default root: the repository this script is in
# Fails when
#   - release/test-clock.list has no test, a line that is not `--test NAME ...` or `not-run NAME @@ <reason>`, a line twice,
#     a name with no proto/klatch/tests/NAME.rs, an exclusion with no reason, or a name both run and excluded,
#   - a file in proto/klatch/tests has code under feature = "test-clock" and the list names it in neither way,
#   - proto/scripts/gate or .github/workflows/ci.yml does not call release/run-test-clock.sh, or has its own
#     `--features test-clock` command outside the list.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "${1:-$here/..}" && pwd)"
list="$root/release/test-clock.list"
tests="$root/proto/klatch/tests"
errs=0
err() { echo "check-test-clock: $*" >&2; errs=1; }

[ -f "$list" ] || { err "release/test-clock.list is missing"; exit 1; }

dups="$(awk '/^[[:space:]]*(#|$)/ { next } { print }' "$list" | sort | uniq -d)"
[ -z "$dups" ] || err "release/test-clock.list has a line twice: $(printf '%s' "$dups" | tr '\n' ';')"

run=""
excluded=""
while IFS= read -r line; do
  read -r first name sep reason <<< "$line" || true
  case "$first" in
    '' | \#*) continue ;;
    --test) run="$run$name"$'\n' ;;
    not-run)
      if [ "$sep" != "@@" ] || [ -z "$reason" ]; then err "release/test-clock.list exclusion has no reason: $line"; fi
      excluded="$excluded$name"$'\n'
      ;;
    *) err "release/test-clock.list line is neither '--test NAME' nor 'not-run NAME @@ reason': $line"; continue ;;
  esac
  [ -f "$tests/$name.rs" ] || err "release/test-clock.list names $name, but proto/klatch/tests/$name.rs is not a file"
done < "$list"
[ -n "$run" ] || err "release/test-clock.list runs no test"

for name in $excluded; do
  if grep -qxF -- "$name" <<< "$run"; then err "$name is both run and excluded in release/test-clock.list"; fi
done

for f in "$tests"/*.rs; do
  [ -e "$f" ] || continue
  # code that exists only in the test-clock build; `not(feature = ...)` is code for the plain build
  code="$(sed 's/not(feature = "test-clock")//g' "$f")"
  grep -qF 'feature = "test-clock"' <<< "$code" || continue
  name="$(basename "$f" .rs)"
  if ! grep -qxF -- "$name" <<< "$run" && ! grep -qxF -- "$name" <<< "$excluded"; then
    err "proto/klatch/tests/$name.rs has test-clock tests that neither CI nor the gate runs: add '--test $name' to release/test-clock.list"
  fi
done

for f in proto/scripts/gate .github/workflows/ci.yml; do
  # comment lines are ignored on both counts
  code="$(grep -v '^[[:space:]]*#' "$root/$f" 2> /dev/null || true)"
  grep -qF 'release/run-test-clock.sh' <<< "$code" || err "$f does not call release/run-test-clock.sh"
  if grep -qE -- '--features[ =]test-clock' <<< "$code"; then
    err "$f has its own test-clock command: put it in release/test-clock.list instead"
  fi
done

[ "$errs" -eq 0 ] || exit 1
echo "check-test-clock: ok"
