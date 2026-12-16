#!/usr/bin/env bash
# Tests for `proto/scripts/shuttle mutations` (#2753): a run that is stopped (SIGTERM, SIGHUP) while a planted bug is written into
# a source file must put the file back, and `SHUTTLE_ONLY` runs one plant. The cargo is a fake that waits, so no build runs.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-shuttle-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

mkdir -p "$work/bin"
printf '#!/bin/sh\nexec /bin/sleep 30\n' > "$work/bin/cargo"
chmod +x "$work/bin/cargo"

# a tree with the one file the chosen plant touches
orig='    for line in BufReader::new(output).lines() {'
fresh() {
  rm -rf "$work/t"; mkdir -p "$work/t/proto/scripts" "$work/t/proto/klatch/src"
  cp "$here/shuttle" "$work/t/proto/scripts/shuttle"
  printf 'fn read() {\n%s\n}\n' "$orig" > "$work/t/proto/klatch/src/client.rs"
}
plant_name='the client reader sends the end marker first'
planted() { grep -q 'let _ = tx.send(None);' "$work/t/proto/klatch/src/client.rs"; }
restored() { [ "$(cat "$work/t/proto/klatch/src/client.rs")" = "$(printf 'fn read() {\n%s\n}' "$orig")" ]; }
wait_planted() { local _i; for _i in $(seq 1 100); do planted && return 0; /bin/sleep 0.1; done; return 1; }
gone() { local _i; for _i in $(seq 1 100); do kill -0 "$1" 2> /dev/null || return 0; /bin/sleep 0.1; done; return 1; }

for sig in TERM HUP; do
  fresh
  ( cd "$work/t" && PATH="$work/bin:$PATH" SHUTTLE_ONLY="$plant_name" exec bash proto/scripts/shuttle mutations ) > "$work/out" 2>&1 &
  runner=$!
  sh "$here/../klatch/tests/common/orphan-guard.sh" $$ "$runner" 600 > /dev/null 2>&1 &
  if wait_planted; then
    py="$(pgrep -P "$runner" | sed -n 1p)"
    kill -"$sig" "$py" 2> /dev/null
    gone "$runner" || { kill -9 "$runner" 2> /dev/null; bad "SIG$sig: the run did not end"; }
    wait "$runner" 2> /dev/null
    if restored; then ok "SIG$sig during a plant puts the source file back"; else bad "SIG$sig left the planted bug: $(cat "$work/t/proto/klatch/src/client.rs")"; fi
  else
    kill -9 "$runner" 2> /dev/null; bad "SIG$sig: the plant was never written: $(cat "$work/out")"
  fi
  pkill -9 -f '/bin/sleep 30' 2> /dev/null
done

# SHUTTLE_ONLY runs the plants whose name contains the text and no others (the other files do not exist in this tree)
fresh
( cd "$work/t" && PATH="$work/bin:$PATH" SHUTTLE_ONLY="no such plant" bash proto/scripts/shuttle mutations ) > "$work/out" 2>&1; rc=$?
if [ "$rc" -ne 0 ] && grep -q 'no plant matches' "$work/out"; then ok "SHUTTLE_ONLY that matches nothing is an error"; else bad "SHUTTLE_ONLY no match rc=$rc: $(cat "$work/out")"; fi

exit "$fails"
