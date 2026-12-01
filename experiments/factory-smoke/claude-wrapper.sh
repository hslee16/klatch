#!/bin/sh
# The `claude` wrapper for factory runs under Orchestrator.inc (#118, #1935; SPEC section 14.3 step 3).
#
# Put it first on the PATH of the factory daemon, under the name `claude`. Every time the factory launches an agent it gives
# that launch one klatch worker bundle from a pool that a person issued beforehand, and then runs the real claude. It issues
# nothing and creates no credential.
#
# A relaunch of the same session takes a NEW bundle, never the earlier one: the smoke run of 2026-12-01 found the bundle of a
# session whose agent had exited already revoked (the SessionEnd hook revokes a worker's credential), so a restart that kept
# it ran with a dead identity. The earlier bundle stays in KLATCH_USED_DIR and is never reused. The pool must therefore hold
# more bundles than workers (one per launch, restarts included).
#
# Environment:
#   CLAUDE_REAL       absolute path of the real claude (required)
#   KLATCH_POOL_DIR   directory of unused *.bundle files a person issued with `klatch worker issue --out-dir`
#   KLATCH_USED_DIR   directory that receives each taken bundle as <AO_SESSION_ID>.<launch number>.bundle (mode 0700), and
#                     launches.log (one line per launch: session, launch number, the bundle's name in the pool, time)
#   AO_SESSION_ID     the factory's session id (letters, digits, dot, underscore, hyphen)
#
# The agent gets KLATCH_IDENTITY_FILE (the path, never the contents) and does not get KLATCH_POOL_DIR, KLATCH_USED_DIR,
# KLATCH_KEY_DIR or CLAUDE_REAL: the factory forwards its whole environment to every agent, and the bundle carries the store
# key, so a key directory in the environment only advertises the key files. KLATCH_HOME is kept (the store's place).
#
# Exit codes: 2 unsafe or missing session id, 3 pool empty, 4 bad configuration.
umask 077

die() { echo "claude-wrapper: $2" >&2; exit "$1"; }

case "${CLAUDE_REAL-}" in /*) ;; *) die 4 "CLAUDE_REAL must be an absolute path" ;; esac
[ -f "$CLAUDE_REAL" ] && [ -x "$CLAUDE_REAL" ] || die 4 "CLAUDE_REAL is not an executable file: $CLAUDE_REAL"

# The factory probes the version and the login before it spawns; a slow answer makes the spawn fail. Answer at once.
case "${1-}" in --version | -v | auth) exec "$CLAUDE_REAL" "$@" ;; esac

[ -n "${KLATCH_POOL_DIR-}" ] && [ -n "${KLATCH_USED_DIR-}" ] || die 4 "KLATCH_POOL_DIR and KLATCH_USED_DIR are required"
[ -d "$KLATCH_POOL_DIR" ] || die 4 "KLATCH_POOL_DIR is not a directory"

sid="${AO_SESSION_ID-}"
case "$sid" in "" | . | .. | -* | *[!A-Za-z0-9._-]*) die 2 "AO_SESSION_ID is missing or not a plain id" ;; esac

if ! mkdir -p "$KLATCH_USED_DIR" || ! chmod 700 "$KLATCH_USED_DIR"; then die 4 "cannot create KLATCH_USED_DIR"; fi

# Take one bundle. A rename is atomic: of two launches racing for one bundle, one rename fails and that launch tries the next.
tmp="$KLATCH_USED_DIR/.take.$sid.$$"
taken=
for b in "$KLATCH_POOL_DIR"/*.bundle; do
  [ -f "$b" ] || continue
  if mv "$b" "$tmp" 2> /dev/null; then taken="$b"; break; fi
done
[ -n "$taken" ] || die 3 "no unused bundle in the pool (a person issues more with klatch worker issue; one is used per launch, restarts included)"

# Name it for the session and the launch number. A hard link fails when the name exists, so two launches of one session never
# share a name.
n=1
while ! ln "$tmp" "$KLATCH_USED_DIR/$sid.$n.bundle" 2> /dev/null; do
  n=$((n + 1))
  [ "$n" -le 1000 ] || { rm -f "$tmp"; die 4 "too many launches for one session"; }
done
rm -f "$tmp"
printf '%s %s %s %s\n' "$sid" "$n" "${taken##*/}" "$(date -u +%Y-%m-%dT%H:%M:%SZ)" >> "$KLATCH_USED_DIR/launches.log"

KLATCH_IDENTITY_FILE="$KLATCH_USED_DIR/$sid.$n.bundle"
export KLATCH_IDENTITY_FILE
real="$CLAUDE_REAL"
unset KLATCH_POOL_DIR KLATCH_USED_DIR KLATCH_KEY_DIR CLAUDE_REAL
exec "$real" "$@"
