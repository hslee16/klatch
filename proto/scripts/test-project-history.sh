#!/usr/bin/env bash
# Tests for proto/scripts/project-history (#2307). relore, relored, curl, security and createdb are FAKES that log how
# they were called. No network, no database, no keychain.
# the ok/bad one-liners and the trap handler are the house test style
# shellcheck disable=SC2015,SC2329
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
ph="${PROJECT_HISTORY_TEST_SCRIPT:-$here/project-history}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-history-test.XXXXXX")"
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }
home="$work/home"; bin="$home/venv/bin"; shim="$work/shim"; log="$work/log"
mkdir -p "$bin" "$shim"
cleanup() { [ -f "$home/serve.pid" ] && kill -9 "$(cat "$home/serve.pid")" 2> /dev/null; rm -rf "$work"; }
trap cleanup EXIT

cat > "$bin/relore" <<'SH'
#!/bin/sh
echo "relore $* | api=${RELORE_API:-} repo=${RELORE_REPO:-}" >> "$FAKE_LOG"
SH
cat > "$bin/relored" <<'SH'
#!/bin/bash
echo "relored $* | gh=${GITHUB_TOKEN:-} ro=${RELORE_GITHUB_TOKEN:-} db=${RELORE_DATABASE_URL:-} clones=${RELORE_CLONE_ROOT:-}" >> "$FAKE_LOG"
if [ "$1" = serve ]; then : > "$FAKE_UP"; exec -a relored-serve sleep 30; fi
SH
cat > "$shim/curl" <<'SH'
#!/bin/sh
[ -e "$FAKE_UP" ]
SH
cat > "$shim/security" <<'SH'
#!/bin/sh
[ -n "$FAKE_KEYCHAIN" ] && { echo "$FAKE_KEYCHAIN"; exit 0; }
exit 44
SH
chmod +x "$bin/relore" "$bin/relored" "$shim/curl" "$shim/security"

run() { # args...; FAKE_KEYCHAIN from the caller
  : > "$log"
  env PATH="$shim:$PATH" KLATCH_RELORE_HOME="$home" FAKE_LOG="$log" FAKE_UP="$work/up" FAKE_KEYCHAIN="${FAKE_KEYCHAIN:-}" \
    GITHUB_TOKEN=broad-token RELORE_API=https://elsewhere.invalid "$ph" "$@" > "$work/out" 2>&1
}
has() { grep -F -- "$1" "$log" > /dev/null; }

run search "claim lapse"; rc=$?
[ "$rc" = 0 ] && has 'relore search claim lapse | api=http://127.0.0.1:8765 repo=hslee16/klatch' \
  && ok "a query goes to the loopback daemon, whatever RELORE_API says" || bad "loopback query (rc=$rc)"
has 'relored serve --port 8765 --host 127.0.0.1' && ok "a query starts the daemon on loopback when it is down" || bad "autostart"
has 'serve --port 8765 --host 127.0.0.1 | gh= ro= ' && ok "serve gets no GitHub token" || bad "serve token"
run thread 12
! has 'relored serve' && has 'relore thread 12' && ok "a running daemon is not started again" || bad "second start"

for bad_api in "--api https://x.invalid" "--api=https://x.invalid" "--ap https://x.invalid"; do
  # shellcheck disable=SC2086
  run search q $bad_api; rc=$?
  [ "$rc" = 2 ] && ! has 'relore search' && ok "refused: $bad_api" || bad "not refused: $bad_api (rc=$rc)"
done
run frobnicate; rc=$?
[ "$rc" = 2 ] && ! has 'relore ' && ok "an unknown verb is refused" || bad "unknown verb (rc=$rc)"

FAKE_KEYCHAIN="" run refresh; rc=$?
[ "$rc" = 4 ] && ! has 'relored ' && grep -F 'security add-generic-password' "$work/out" > /dev/null \
  && ok "refresh without a token stops and says how to store one; GITHUB_TOKEN is not borrowed" || bad "no token (rc=$rc)"

FAKE_KEYCHAIN=read-only-token run refresh; rc=$?
[ "$rc" = 0 ] && has 'relored backfill --repo hslee16/klatch --no-graphql --no-authority | gh= ro=read-only-token db=postgresql+psycopg://localhost/klatch_relore' \
  && ok "the first refresh backfills over REST only, with the read-only token only" || bad "backfill (rc=$rc)"
has 'relored clone --repo hslee16/klatch' && has "clones=$home/clones" && ok "refresh updates the working clone" || bad "clone"
FAKE_KEYCHAIN=read-only-token run refresh
has 'relored poll --repo hslee16/klatch --once' && ! has 'backfill' && ok "a later refresh polls instead" || bad "poll"

pid="$(cat "$home/serve.pid" 2> /dev/null)"
run down; rc=$?
[ "$rc" = 0 ] && [ -n "$pid" ] && [ ! -e "$home/serve.pid" ] && ! kill -0 "$pid" 2> /dev/null \
  && ok "down stops the daemon and removes the pid file" || bad "down (rc=$rc)"

rm -rf "$home/venv"
run search q; rc=$?
[ "$rc" = 3 ] && grep -F 'project-history setup' "$work/out" > /dev/null && ok "not installed says to run setup" || bad "not installed (rc=$rc)"

[ "$fails" = 0 ] && { echo "project-history: all passed"; exit 0; }
echo "project-history: $fails failed"; exit 1
