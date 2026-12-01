#!/bin/sh
# A throwaway `claude` wrapper for the Orchestrator.inc smoke run (#118; SPEC section 14.3 step 3).
#
# Put it first on the PATH of the factory daemon, under the name `claude`. It gives each factory session one klatch worker
# bundle from a pool that a person issued beforehand, and then runs the real claude. It is a stand-in for the tested wrapper
# of the F-local driver work, which replaces it; it issues nothing and creates no credential.
#
# Environment:
#   CLAUDE_REAL       absolute path of the real claude (required)
#   KLATCH_POOL_DIR   directory of unused *.bundle files a person issued with `klatch worker issue --out-dir`
#   KLATCH_USED_DIR   directory that receives each taken bundle as <AO_SESSION_ID>.bundle (created mode 0700)
#   AO_SESSION_ID     the factory's session id: one session, one bundle, kept on restore and resume
#
# Exit codes: 2 unsafe or missing session id, 3 pool empty, 4 bad configuration. Never prints a bundle's contents; only the
# path goes to the agent, in KLATCH_IDENTITY_FILE.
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

mine="$KLATCH_USED_DIR/$sid.bundle"
if [ ! -f "$mine" ]; then
  if ! mkdir -p "$KLATCH_USED_DIR" || ! chmod 700 "$KLATCH_USED_DIR"; then die 4 "cannot create KLATCH_USED_DIR"; fi
  taken=
  for b in "$KLATCH_POOL_DIR"/*.bundle; do
    [ -f "$b" ] || continue
    # A rename is atomic: of two launches racing for one bundle, one rename fails and that launch tries the next.
    if mv "$b" "$mine" 2> /dev/null; then taken=1; break; fi
  done
  [ -n "$taken" ] || die 3 "no unused bundle in the pool (a person issues more with klatch worker issue)"
fi

KLATCH_IDENTITY_FILE="$mine"
export KLATCH_IDENTITY_FILE
exec "$CLAUDE_REAL" "$@"
