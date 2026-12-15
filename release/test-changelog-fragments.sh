#!/usr/bin/env bash
# release/changelog-fragments.sh must accept good fragments, reject bad ones, and group them by category.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-fragments.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
fresh() { rm -rf "$work/t"; mkdir -p "$work/t/changelog.d"; echo '# readme' > "$work/t/changelog.d/README.md"; }
write() { printf '%b' "$2" > "$work/t/changelog.d/$1"; }
expect_ok() { if "$here/changelog-fragments.sh" check "$work/t" > /dev/null 2>&1; then echo "  ok  accepts: $1"; else echo "FAIL  rejected: $1" >&2; fails=1; fi; }
expect_fail() { if "$here/changelog-fragments.sh" check "$work/t" > /dev/null 2>&1; then echo "FAIL  did not notice: $1" >&2; fails=1; else echo "  ok  notices: $1"; fi; }
expect_msg() {
  local err
  if err="$("$here/changelog-fragments.sh" check "$work/t" 2>&1 > /dev/null)"; then echo "FAIL  did not notice: $1" >&2; fails=1
  elif grep -q -- "$2" <<< "$err"; then echo "  ok  notices: $1 ($2)"
  else echo "FAIL  wrong message for $1: $err" >&2; fails=1; fi
}

fresh; expect_ok "no fragments"
fresh; write 495-a.added.md '- One thing.\n'; write 500-b.fixed.md '- Another.\n- And more.\n'; expect_ok "two good fragments"
fresh; write bad.md '- x\n'; expect_fail "a name with no category"
fresh; write bad.invented.md '- x\n'; expect_fail "an unknown category"
fresh; write bad.added.md ''; expect_fail "an empty file"
fresh; write bad.added.md 'no bullet\n'; expect_fail "a line without a bullet"
fresh; write bad.added.md "- a \xe2\x80\x94 b\n"; expect_fail "an em dash"
fresh; printf -- '- a\0b\n' > "$work/t/changelog.d/nul.fixed.md"; expect_msg "a NUL byte" "contains a NUL byte"
fresh; printf -- '- a\001b\n' > "$work/t/changelog.d/ctl.fixed.md"; expect_msg "a control character" "contains a control character"
fresh; printf -- '- a\033[0mb\n' > "$work/t/changelog.d/esc.fixed.md"; expect_msg "an escape character" "contains a control character"
fresh; printf -- '- a\r\n' > "$work/t/changelog.d/cr.fixed.md"; expect_msg "a carriage return" "contains a control character"
fresh; printf -- '- tab\there caf\303\251\n' > "$work/t/changelog.d/ok.fixed.md"; expect_ok "a tab and UTF-8"
fresh; write 'topic.[a-z]*.md' '- x\n'; expect_msg "a regex-shaped category" "BAD NAME"
fresh; write 'other.added changed.md' '- x\n'; expect_msg "a category with a space" "BAD NAME"
fresh; write good.fixed.md '- ok\n'; write 'topic.[a-z]*.md' '- x\n'
if "$here/changelog-fragments.sh" collect "$work/t" > /dev/null 2>&1; then echo "FAIL  collect exited 0 with a skipped fragment" >&2; fails=1; else echo "  ok  collect fails on a fragment it would skip"; fi
fresh; write 1-a.added.md '- First.\n'; write 2-b.fixed.md '- Second.\n'; write 3-c.added.md '- Third.\n'
out="$("$here/changelog-fragments.sh" collect "$work/t")"
if [ "$(grep -c '^### ' <<< "$out")" = 2 ] && grep -q '^### Added' <<< "$out" && grep -q '^### Fixed' <<< "$out" \
  && [ "$(grep -n 'First\|Third\|Second' <<< "$out" | cut -d: -f1 | tr '\n' ' ')" = "3 4 8 " ]; then
  echo "  ok  collect groups by category"
else echo "FAIL  collect output wrong:" >&2; echo "$out" >&2; fails=1; fi
exit "$fails"
