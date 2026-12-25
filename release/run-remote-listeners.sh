#!/usr/bin/env bash
# Lint and test klatch-server with --features remote-listeners (#3264): the mutual TLS listener and the WebSocket route,
# which no default build compiles. The local gate calls this, so the nightly gate on main runs it too; PR CI does not.
# It skips only when this branch changes neither klatch-server, the workspace's Cargo files nor this script. With no
# change to compare (main itself, or no origin/main), it runs.
set -euo pipefail
cd "$(dirname "$0")/.."

changed=""
if base="$(git merge-base HEAD origin/main 2>/dev/null)"; then
  changed="$(git diff --name-only "$base" HEAD)"
fi
if [ -n "$changed" ]; then
  wanted=""
  while IFS= read -r file; do
    case "$file" in
      proto/klatch-server/* | proto/Cargo.toml | proto/Cargo.lock | release/run-remote-listeners.sh) wanted=1 ;;
    esac
  done <<< "$changed"
  if [ -z "$wanted" ]; then
    echo "remote-listeners: skipped, no change under proto/klatch-server or the workspace Cargo files"
    exit 0
  fi
fi

cd proto
# the wire tests run the klatch binary
cargo build -p klatch --locked
cargo clippy -p klatch-server --features remote-listeners --all-targets --locked -- -D warnings
cargo test -p klatch-server --features remote-listeners --locked
