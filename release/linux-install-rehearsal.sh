#!/usr/bin/env bash
# The Linux half of the clean-machine install rehearsal (#1253): install a PUBLISHED klatch by each Linux method of the
# README in a fresh container, run the quickstart, `doctor`, an admin act and the uninstall, and report each step. The macOS
# half (brew, Keychain) stays a person's.
#
#   release/linux-install-rehearsal.sh [--dry-run] [--method pipx|installer|cargo]... <semver>
#
# Needs docker and the network (the containers download the packages). Nothing of this machine goes in: no mount, no
# environment variable, no credential; the in-container script arrives on standard input and the container is removed.
# Images (override to rehearse another distribution): REHEARSAL_IMAGE (pipx and installer), REHEARSAL_IMAGE_CARGO.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
usage() { echo "usage: release/linux-install-rehearsal.sh [--dry-run] [--method pipx|installer|cargo]... <semver, like 0.2.0-alpha.4>" >&2; exit 2; }

dry=0; version=""; methods=()
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) dry=1; shift ;;
    --method) case "${2:-}" in pipx|installer|cargo) methods+=("$2"); shift 2 ;; *) usage ;; esac ;;
    -*) usage ;;
    *) [ -z "$version" ] || usage; version="$1"; shift ;;
  esac
done
re='^([0-9]+\.[0-9]+\.[0-9]+)(-(alpha|beta|rc|dev)\.([0-9]+))?$'
[[ "$version" =~ $re ]] || usage
core="${BASH_REMATCH[1]}"; kind="${BASH_REMATCH[3]}"; num="${BASH_REMATCH[4]}"
case "$kind" in
  "") pypi="$core" ;;
  dev) pypi="$core.dev$num" ;;
  alpha) pypi="${core}a$num" ;;
  beta) pypi="${core}b$num" ;;
  rc) pypi="${core}rc$num" ;;
esac
[ "${#methods[@]}" -gt 0 ] || methods=(pipx installer cargo)

name=""
cleanup() { [ -z "$name" ] || docker rm -f "$name" > /dev/null 2>&1 || true; name=""; }
trap cleanup EXIT
trap 'exit 130' INT TERM

fail=0; report=()
for method in "${methods[@]}"; do
  image="${REHEARSAL_IMAGE:-python:3.12-slim}"
  [ "$method" != cargo ] || image="${REHEARSAL_IMAGE_CARGO:-rust:latest}"
  # shellcheck disable=SC2016 # expanded inside the container
  cmd=(docker run -i --name "klatch-install-rehearsal-$method-$$" "$image"
    bash -c 'cat > /tmp/rehearsal.sh && exec bash /tmp/rehearsal.sh "$@"' rehearsal "$method" "$version" "$pypi" "v$pypi")
  if [ "$dry" -eq 1 ]; then printf '%q ' "${cmd[@]}"; printf '< release/linux-install-rehearsal-inner.sh\n'; continue; fi
  echo "== $method ($image)"
  name="klatch-install-rehearsal-$method-$$"
  if "${cmd[@]}" < "$here/linux-install-rehearsal-inner.sh"; then report+=("PASS $method"); else report+=("FAIL $method"); fail=1; fi
  cleanup
done
[ "$dry" -eq 1 ] || printf '%s\n' "${report[@]}"
exit "$fail"
