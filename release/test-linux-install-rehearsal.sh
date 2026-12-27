#!/usr/bin/env bash
# release/linux-install-rehearsal.sh must start one fresh container per install method with nothing of the host in it (no
# mount, no environment variable, no credential), remove it, and report a failed method (#1253). No docker and no network:
# docker is a fake that records its arguments.
# shellcheck disable=SC2015
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-install-rehearsal.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  ok  $1"; }
bad() { echo "FAIL  $1" >&2; fails=1; }
bin="$work/bin"; mkdir -p "$bin"
cat > "$bin/docker" <<'FAKE'
#!/bin/sh
echo "$*" >> "$FAKE_DIR/calls.log"
if [ "$1" = run ]; then
  cat > "$FAKE_DIR/stdin"
  case "$*" in *"$FAKE_FAIL"*) exit 1 ;; esac
fi
exit 0
FAKE
chmod +x "$bin/docker"
script="$here/linux-install-rehearsal.sh"
run() { rm -f "$work/calls.log"; env PATH="$bin:$PATH" FAKE_DIR="$work" FAKE_FAIL="${FAKE_FAIL:-none-of-them}" GH_TOKEN=ghp_DUMMY "$script" "$@" > "$work/out" 2>&1; }
runs() { grep -c '^run ' "$work/calls.log" || true; }

if run 0.2.0-alpha.4; then ok "three methods pass with a passing container"; else bad "the default run failed: $(head -5 "$work/out")"; fi
[ "$(runs)" = 3 ] && ok "one container per method" || bad "expected 3 containers, got $(runs)"
for m in pipx installer cargo; do
  grep -q "^run .* $m 0.2.0-alpha.4 0.2.0a4 v0.2.0a4$" "$work/calls.log" && ok "$m gets the version in every spelling" || bad "$m arguments: $(grep '^run ' "$work/calls.log")"
done
grep -qE '(^| )(-v|--volume|--mount|-e|--env|--env-file|--privileged|--network=host)( |=|$)' "$work/calls.log" && bad "something of the host is passed in" || ok "no mount and no environment is passed in"
grep -q ghp_DUMMY "$work/calls.log" "$work/out" "$work/stdin" && bad "a token reached the container or the output" || ok "no token is passed or printed"
cmp -s "$work/stdin" "$here/linux-install-rehearsal-inner.sh" && ok "the in-container script arrives on stdin" || bad "stdin is not the in-container script"
[ "$(grep -c '^rm -f klatch-install-rehearsal-' "$work/calls.log")" = 3 ] && ok "every container is removed" || bad "containers are not removed"

FAKE_FAIL=" installer " run 0.2.0-alpha.4 && bad "a failed method exited 0" || ok "a failed method fails the run"
[ "$(runs)" = 3 ] && ok "the other methods still run" || bad "a failure stopped the run"
grep -q "^FAIL installer$" "$work/out" && grep -q "^PASS cargo$" "$work/out" && ok "each method is reported" || bad "no per-method report: $(cat "$work/out")"

run --method cargo 0.2.0-alpha.4 && [ "$(runs)" = 1 ] && ok "--method runs one" || bad "--method: $(cat "$work/out")"
run --dry-run 0.2.0-alpha.4 && [ ! -e "$work/calls.log" ] && grep -q "docker run" "$work/out" && ok "--dry-run prints and calls nothing" || bad "--dry-run: $(cat "$work/out")"
run 0.2.0a4 && bad "a PEP 440 spelling passed" || ok "a version that is not SemVer fails"
run --method brew 0.2.0-alpha.4 && bad "brew passed" || ok "an unknown method fails"

[ "$fails" -eq 0 ] && echo "test-linux-install-rehearsal: ok" || { echo "test-linux-install-rehearsal: FAILED" >&2; exit 1; }
