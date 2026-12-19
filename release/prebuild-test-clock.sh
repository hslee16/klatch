#!/usr/bin/env bash
# Build the test-clock klatch that the klatch-bench tests drive, into the directory they look in (target/bench-bin), with the
# arguments `build_args` in proto/klatch-bench/src/lib.rs uses for a debug build. CI runs it in a step of its own before the
# test run, so the build time shows as a step and not as the first of six slow tests (#3151). Run from anywhere; no arguments.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/../proto"
cargo build -q -p klatch --features test-clock --target-dir target/bench-bin
