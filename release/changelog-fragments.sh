#!/usr/bin/env bash
# Changelog fragments (#502): one file per change in changelog.d/, named <topic>.<category>.md, so parallel pull
# requests do not collide on the same lines of CHANGELOG.md.
#   release/changelog-fragments.sh check [root]     fail on a badly named or badly formed fragment
#   release/changelog-fragments.sh collect [root]   print the entries grouped by category, ready to paste
#   release/changelog-fragments.sh uncovered [root] [since]   list the pull requests merged since a tag (default: the last one)
#                                                   that no fragment covers, one line each from the PR title (#3112); changes nothing
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
mode="${1:-check}"
root="${2:-$(cd "$here/.." && pwd)}"
dir="$root/changelog.d"
categories="added changed deprecated removed fixed security"

fragments() { find "$dir" -maxdepth 1 -type f -name '*.md' ! -name README.md | sort; }

# Exact comparison against the list: the name is data, never a pattern (#2888).
valid_category() { local c; for c in $categories; do [ "$c" = "$1" ] && return 0; done; return 1; }

# Byte-level counts through tr, which is identical on BSD and GNU (grep treats NUL and binary input differently per platform).
# nul_bytes: bytes in the file minus bytes left after deleting NUL. ctl_bytes: bytes other than tab, newline, printable ASCII and
# high bytes (UTF-8), counted in the C locale so the ranges are bytes.
nul_bytes() { echo $(( $(LC_ALL=C wc -c < "$1") - $(LC_ALL=C tr -d '\000' < "$1" | LC_ALL=C wc -c) )); }
ctl_bytes() { LC_ALL=C tr -d '\011\012\040-\176\200-\377' < "$1" | LC_ALL=C tr -d '\000' | LC_ALL=C wc -c | tr -d ' '; }

check() {
  local fail=0 f base cat
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    base="$(basename "$f" .md)"
    cat="${base##*.}"
    if [ "$cat" = "$base" ] || ! valid_category "$cat"; then
      echo "BAD NAME  $f: expected <topic>.<category>.md with a category of: $categories" >&2; fail=1
    fi
    if [ ! -s "$f" ]; then echo "EMPTY     $f" >&2; fail=1; fi
    if [ "$(nul_bytes "$f")" -gt 0 ]; then echo "NUL BYTE  $f: contains a NUL byte" >&2; fail=1; fi
    if [ "$(ctl_bytes "$f")" -gt 0 ]; then echo "CONTROL   $f: contains a control character (only tab and newline are allowed)" >&2; fail=1; fi
    if grep -qv '^- ' "$f"; then echo "BAD LINE  $f: every line must start with '- '" >&2; fail=1; fi
    if grep -q $'\xe2\x80\x94' "$f"; then echo "EM DASH   $f" >&2; fail=1; fi
  done < <(fragments)
  return "$fail"
}

collect() {
  local cat f files total=0 printed=0
  total="$(fragments | wc -l | tr -d ' ')"
  for cat in $categories; do
    files="$(fragments | grep "\\.$cat\\.md\$" || true)"
    [ -n "$files" ] || continue
    printed=$((printed + $(wc -l <<< "$files" | tr -d ' ')))
    printf '### %s\n\n' "$(tr '[:lower:]' '[:upper:]' <<< "${cat:0:1}")${cat:1}"
    while IFS= read -r f; do cat "$f"; done <<< "$files"
    echo
  done
  if [ "$printed" -ne "$total" ]; then
    echo "collect: $((total - printed)) fragment(s) not in any category would have been dropped" >&2; return 1
  fi
}

# The pull requests merged since a tag whose number or ticket no fragment names, one `- TITLE (#N)` line each, from the merge
# commit GitHub writes ("Merge pull request #N from user/alee/TICKET-slug", the PR title as the body). A fragment covers a PR
# when its file name starts with the branch's ticket number, or when any fragment names #N or #TICKET. A user visible change
# still needs a real fragment (CONTRIBUTING.md); these lines are what a release reviewer starts from. Read only; no network.
uncovered() {
  local since="${1:-}" n branch title ticket subject covered
  if [ -z "$since" ]; then since="$(git -C "$root" describe --tags --abbrev=0 2> /dev/null || true)"; fi
  if [ -z "$since" ] || ! git -C "$root" rev-parse -q --verify "$since^{commit}" > /dev/null; then
    echo "uncovered: unknown starting point '${since}' (pass a tag or commit)" >&2; return 2
  fi
  local names text
  names="$(fragments | while IFS= read -r f; do basename "$f"; done)"
  text="$(fragments | while IFS= read -r f; do cat "$f"; done)"
  while IFS=$'\t' read -r subject title; do
    [[ "$subject" =~ ^Merge\ pull\ request\ \#([0-9]+)\ from\ [^/]+/(.*)$ ]] || continue
    n="${BASH_REMATCH[1]}"; branch="${BASH_REMATCH[2]}"
    ticket=""; [[ "$branch" =~ (^|/)([0-9]+)- ]] && ticket="${BASH_REMATCH[2]}"
    covered=0
    if grep -qE "(^|[^0-9])#$n([^0-9]|\$)" <<< "$text"; then covered=1; fi
    if [ -n "$ticket" ]; then
      if grep -qE "^$ticket-" <<< "$names"; then covered=1; fi
      if grep -qE "(^|[^0-9])#$ticket([^0-9]|\$)" <<< "$text"; then covered=1; fi
    fi
    [ "$covered" = 1 ] || printf -- '- %s (#%s)\n' "$title" "$n"
  done < <(git -C "$root" log --merges --first-parent --format='%s%x09%b' "$since..HEAD" | awk -F'\t' 'NF>=2{print $1"\t"$2}')
}

case "$mode" in
  check) check ;;
  collect) check && collect ;;
  uncovered) uncovered "${3:-}" ;;
  *) echo "usage: $0 check|collect|uncovered [root] [since]" >&2; exit 2 ;;
esac
