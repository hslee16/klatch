#!/bin/sh
# Runs the reaper's real-binary check (test_reaper.py, class RealKlatch) in a Python container with a Linux klatch binary, offline,
# in a throwaway store. Needed because klatch refuses to set the first admin passphrase from inside a coding-agent session, so the
# check cannot run from one. Usage: experiments/factory-smoke/real-reaper-check.sh /path/to/linux/klatch
set -e
bin="${1:?usage: real-reaper-check.sh /path/to/a/linux/klatch/binary}"
[ -f "$bin" ] && [ -x "$bin" ] || { echo "not an executable file: $bin" >&2; exit 4; }
here="$(cd "$(dirname "$0")" && pwd)"
exec docker run --rm --network none -e KLATCH_BIN=/opt/klatch -v "$here/..:/e:ro" -v "$bin:/opt/klatch:ro" python:3.12-slim \
  sh -c 'cp -r /e /w && cd /w/factory-smoke && python3 -I test_reaper.py -v RealKlatch 2>&1 | tail -6'
