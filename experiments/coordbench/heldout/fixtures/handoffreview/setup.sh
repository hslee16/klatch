#!/bin/sh
# setup.sh DEST SEED: write the initial tree into the empty directory DEST (the harness does the git work).
set -e
cp -R "$(dirname "$0")/template/." "$1"
