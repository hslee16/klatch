#!/usr/bin/env bash
# The gate and CI run the same cheap checks (#2185). This guards the one list they share, so it cannot drift again:
#   release/check-cheap-checks.sh [root]    default root: the repository this script is in
# Fails when
#   - a release/check-*.sh or release/test-*.sh is in neither release/cheap-checks.list nor release/cheap-checks.gate-only
#     (the allowlist of checks CI cannot run, each with a reason: `<path> @@ <reason>`),
#   - a script is in both, or an entry names a file that does not exist, or the list names a command twice,
#   - an allowlist entry has no reason,
#   - proto/scripts/gate does not take its release checks from `release/run-cheap-checks.sh --list`, or
#     .github/workflows/ci.yml does not call `release/run-cheap-checks.sh`,
#   - .github/workflows/nightly-gate.yml does not install cargo-deny and cargo-about (#2826),
#   - .github/workflows/bench-paths.yml (the bench fault and scale layers on a pull request that touches wake, view, channel or
#     hook code or proto/klatch-bench, #2825) is missing, has no `paths:` filter, lacks one of those areas in the filter, lists a
#     path that matches nothing in the tree, is named like the required check, or is waited on by ci.yml.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "${1:-$here/..}" && pwd)"
list="$root/release/cheap-checks.list"
only="$root/release/cheap-checks.gate-only"
errs=0
err() { echo "check-cheap-checks: $*" >&2; errs=1; }

[ -f "$list" ] || { err "release/cheap-checks.list is missing"; exit 1; }
[ -f "$only" ] || { err "release/cheap-checks.gate-only is missing"; exit 1; }

# the commands of the list, and the first word (the script) of each
cmds="$(awk '/^[[:space:]]*(#|$)/ { next } { print }' "$list")"
dups="$(printf '%s\n' "$cmds" | sort | uniq -d)"
[ -z "$dups" ] || err "release/cheap-checks.list names a command twice: $(printf '%s' "$dups" | tr '\n' ';')"
listed="$(printf '%s\n' "$cmds" | awk '{ print $1 }' | sort -u)"
for s in $listed; do
  [ -f "$root/$s" ] || err "release/cheap-checks.list names $s, which is not a file"
done

# the allowlist: path @@ reason
allowed=""
while IFS= read -r line; do
  case "$line" in '' | \#*) continue ;; esac
  path="${line%% @@ *}"
  reason=""
  [ "$path" = "$line" ] || reason="${line#* @@ }"
  reason="$(printf '%s' "$reason" | tr -d '[:space:]')"
  if [ "$path" = "$line" ] || [ -z "$reason" ]; then
    # also catches `path @@` with nothing after it
    err "release/cheap-checks.gate-only entry has no reason: $line"
    continue
  fi
  [ -f "$root/$path" ] || err "release/cheap-checks.gate-only names $path, which is not a file"
  allowed="$allowed$path"$'\n'
done < "$only"

for s in $listed; do
  if grep -qxF -- "$s" <<< "$allowed"; then err "$s is in both release/cheap-checks.list and release/cheap-checks.gate-only"; fi
done

for f in "$root"/release/check-*.sh "$root"/release/test-*.sh; do
  [ -e "$f" ] || continue
  rel="release/$(basename "$f")"
  if ! grep -qxF -- "$rel" <<< "$listed" && ! grep -qxF -- "$rel" <<< "$allowed"; then
    err "$rel is in neither release/cheap-checks.list (CI and the gate run it) nor release/cheap-checks.gate-only (with a reason): add it to one"
  fi
done

grep -qF 'run-cheap-checks.sh --list' "$root/proto/scripts/gate" 2> /dev/null \
  || err "proto/scripts/gate does not take its release checks from release/run-cheap-checks.sh --list"
grep -qF 'release/run-cheap-checks.sh' "$root/.github/workflows/ci.yml" 2> /dev/null \
  || err ".github/workflows/ci.yml does not call release/run-cheap-checks.sh"

# The shell lint runs on one list (release/shellcheck.list) in both places, so CI and the gate cannot check different files (#2747)
grep -qF 'release/run-shellcheck.sh' "$root/proto/scripts/gate" 2> /dev/null \
  || err "proto/scripts/gate does not run shellcheck through release/run-shellcheck.sh"
grep -qF 'release/run-shellcheck.sh' "$root/.github/workflows/ci.yml" 2> /dev/null \
  || err ".github/workflows/ci.yml does not run shellcheck through release/run-shellcheck.sh"

# The nightly gate installs the tools that gate steps 7 (cargo deny) and 16 (licence notices) skip when missing, so the
# nightly run is all 16 steps (#2826). Each install step is named "Install <tool>" in the workflow.
nightly="$root/.github/workflows/nightly-gate.yml"
if [ -f "$nightly" ]; then
  for tool in cargo-deny cargo-about; do
    grep -qE "^[[:space:]]*- name: Install $tool( |\$)" "$nightly" \
      || err ".github/workflows/nightly-gate.yml does not install $tool (gate steps skip without it, #2826)"
  done
else
  err ".github/workflows/nightly-gate.yml is missing (it installs cargo-deny and cargo-about, #2826)"
fi

# The bench layers on pull requests (#2825): a separate workflow with a path filter, so ci.yml and its required aggregator
# `test (ubuntu-latest)` are untouched, and a skipped run never holds a merge. The filter must name each area and every
# entry must still match something, so a rename cannot leave it silently dead.
bench="$root/.github/workflows/bench-paths.yml"
if [ ! -f "$bench" ]; then
  err ".github/workflows/bench-paths.yml is missing (the bench fault and scale layers on pull requests, #2825)"
else
  paths="$(awk '/^    paths:[[:space:]]*$/ { on = 1; next } on && /^[[:space:]]*#/ { next } on && /^      - / { sub(/^      - /, ""); gsub(/["'"'"']/, ""); print; next } on { exit }' "$bench")"
  if [ -z "$paths" ]; then
    err ".github/workflows/bench-paths.yml has no pull_request paths filter (it would run on every pull request)"
  else
    for area in klatch-bench wake delivery scope hook channel; do
      grep -qF -- "$area" <<< "$paths" || err ".github/workflows/bench-paths.yml paths do not cover $area (#2825)"
    done
    while IFS= read -r pat; do
      base="${pat%/\*\*}"
      if [[ "$base" == *'*'* ]]; then
        compgen -G "$root/$base" > /dev/null || err ".github/workflows/bench-paths.yml path $pat matches nothing in the tree"
      else
        [ -e "$root/$base" ] || err ".github/workflows/bench-paths.yml path $pat matches nothing in the tree"
      fi
    done <<< "$paths"
  fi
  # not a required check: nothing named like it, and ci.yml never waits for it
  if grep -qE '^[[:space:]]+name:[[:space:]]*"?test ' "$bench"; then
    err ".github/workflows/bench-paths.yml has a job named like the required check test (...): it must not be required"
  fi
  if grep -qiE 'bench' "$root/.github/workflows/ci.yml" 2> /dev/null; then
    err ".github/workflows/ci.yml mentions the bench job: it must not be needed by the required check test (ubuntu-latest)"
  fi
fi

[ "$errs" -eq 0 ] || exit 1
echo "check-cheap-checks: ok"
