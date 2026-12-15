#!/usr/bin/env bash
# release/check-cheap-checks.sh notices a release check that neither release/cheap-checks.list nor the gate-only allowlist
# names, and a gate or CI that stops calling the shared runner (#2185). Temp trees, nothing mocked.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-cheapchecks-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  ok  $1"; }
bad() { echo "FAIL  $1" >&2; fails=1; }
r="$work/r"
mk() { : > "$r/$1"; chmod +x "$r/$1"; }
fresh() {
  rm -rf "$r"; mkdir -p "$r/release" "$r/proto/scripts" "$r/.github/workflows"
  mk release/check-a.sh; mk release/test-a.sh; mk release/check-b.sh; mk release/fragments.sh
  printf '# c\nrelease/check-a.sh\nrelease/test-a.sh\nrelease/fragments.sh check\n' > "$r/release/cheap-checks.list"
  printf '# c\nrelease/check-b.sh @@ needs a built archive\n' > "$r/release/cheap-checks.gate-only"
  printf 'release/run-cheap-checks.sh --list\ncheck release/run-shellcheck.sh\n' > "$r/proto/scripts/gate"
  printf 'run: release/run-cheap-checks.sh\nrun: release/run-shellcheck.sh\n' > "$r/.github/workflows/ci.yml"
  printf '  - name: Install cargo-deny (pinned)\n  - name: Install cargo-about (pinned)\n' > "$r/.github/workflows/nightly-gate.yml"
  # the path-filtered bench workflow (#2825): the paths exist in the tree, the workflow lists them
  mkdir -p "$r/proto/klatch-bench/src" "$r/proto/klatch/src/domain" "$r/proto/klatch-server/src/channel"
  : > "$r/proto/klatch/src/domain/wake_path.rs"; : > "$r/proto/klatch/src/domain/delivery.rs"
  : > "$r/proto/klatch/src/domain/hook.rs"; : > "$r/proto/klatch/src/domain/scope.rs"; : > "$r/proto/klatch-server/src/channel.rs"
  bench_yml
}
bench_yml() {
  { printf 'name: Bench on paths\non:\n  pull_request:\n    paths:\n'
    for p in "proto/klatch-bench/**" "proto/klatch/src/domain/wake_*.rs" "proto/klatch/src/domain/delivery.rs" \
      "proto/klatch/src/domain/hook.rs" "proto/klatch/src/domain/scope.rs" "proto/klatch-server/src/channel.rs" "proto/klatch-server/src/channel/**"; do
      printf '      - "%s"\n' "$p"
    done
    printf 'jobs:\n  bench:\n    name: bench fault and scale (paths)\n    runs-on: ubuntu-latest\n'
  } > "$r/.github/workflows/bench-paths.yml"
}
run() { "$here/check-cheap-checks.sh" "$r" > "$work/out" 2>&1; }
expect_ok() { if run; then ok "passes: $1"; else bad "failed: $1: $(cat "$work/out")"; fi; }
expect_fail() { if run; then bad "did not notice: $1"; else ok "notices: $1"; fi; }
out_has() { if grep -qF -- "$1" "$work/out"; then ok "message has: $1"; else bad "message lacks '$1': $(cat "$work/out")"; fi; }

fresh; expect_ok "a consistent tree"
fresh; mk release/test-new.sh
expect_fail "a new release test in neither the list nor the allowlist"; out_has "release/test-new.sh"
fresh; mk release/check-new.sh
expect_fail "a new release check in neither the list nor the allowlist"; out_has "release/check-new.sh"
fresh; mk release/test-new.sh; printf 'release/test-new.sh @@ slow\n' >> "$r/release/cheap-checks.gate-only"
expect_ok "a new test named in the allowlist with a reason"
fresh; printf 'release/check-b.sh\n' >> "$r/release/cheap-checks.list"; expect_fail "a script in both the list and the allowlist"
fresh; printf 'release/check-b.sh @@\n' > "$r/release/cheap-checks.gate-only"; expect_fail "an allowlist entry with no reason"
fresh; printf 'release/missing.sh\n' >> "$r/release/cheap-checks.list"; expect_fail "a list entry that is not a file"; out_has "release/missing.sh"
fresh; printf 'release/check-a.sh\n' >> "$r/release/cheap-checks.list"; expect_fail "a duplicate list entry"
fresh; printf 'release/gone.sh @@ x\n' >> "$r/release/cheap-checks.gate-only"; expect_fail "an allowlist entry that is not a file"
fresh; printf 'nothing\n' > "$r/proto/scripts/gate"; expect_fail "a gate that does not call the shared runner"; out_has "gate"
fresh; printf 'nothing\n' > "$r/.github/workflows/ci.yml"; expect_fail "a CI workflow that does not call the shared runner"; out_has "ci.yml"
fresh; printf 'release/run-cheap-checks.sh --list\n' > "$r/proto/scripts/gate"; expect_fail "a gate that does not call the shared shellcheck runner (#2747)"; out_has "run-shellcheck"
fresh; printf 'run: release/run-cheap-checks.sh\n' > "$r/.github/workflows/ci.yml"; expect_fail "a CI workflow that does not call the shared shellcheck runner (#2747)"; out_has "run-shellcheck"
fresh; rm "$r/.github/workflows/nightly-gate.yml"; expect_fail "no nightly gate workflow (#2826)"; out_has "nightly-gate.yml"
fresh; printf '  - name: Install cargo-about (pinned)\n' > "$r/.github/workflows/nightly-gate.yml"; expect_fail "a nightly gate that does not install cargo-deny (#2826)"; out_has "cargo-deny"
fresh; printf '  - name: Install cargo-deny (pinned)\n' > "$r/.github/workflows/nightly-gate.yml"; expect_fail "a nightly gate that does not install cargo-about (#2826)"; out_has "cargo-about"

# the path-filtered bench workflow (#2825)
fresh; rm "$r/.github/workflows/bench-paths.yml"; expect_fail "no bench-paths workflow"; out_has "bench-paths.yml"
fresh; sed -i.bak '/channel/d' "$r/.github/workflows/bench-paths.yml"; expect_fail "a bench path list without the channel code"; out_has "channel"
fresh; sed -i.bak '/klatch-bench/d' "$r/.github/workflows/bench-paths.yml"; expect_fail "a bench path list without proto/klatch-bench"; out_has "klatch-bench"
fresh; sed -i.bak '/scope/d' "$r/.github/workflows/bench-paths.yml"; expect_fail "a bench path list without the view code"; out_has "scope"
fresh; sed -i.bak '/wake_/d' "$r/.github/workflows/bench-paths.yml"; expect_fail "a bench path list without the wake code"; out_has "wake"
fresh; rm "$r/proto/klatch/src/domain/hook.rs"; expect_fail "a bench path that matches nothing in the tree"; out_has "hook.rs"
fresh; sed -i.bak 's/^    paths:$/    branches: [main]/' "$r/.github/workflows/bench-paths.yml"; expect_fail "a bench workflow with no paths filter"; out_has "paths"
fresh; sed -i.bak 's/name: bench fault/name: test (ubuntu-latest) bench fault/' "$r/.github/workflows/bench-paths.yml"; expect_fail "a bench job named like the required check"; out_has "required"
fresh; printf '    needs: [lint, bench]\n' >> "$r/.github/workflows/ci.yml"; expect_fail "ci.yml waiting for the bench job"; out_has "ci.yml"

# the runner itself
printf '# comment\n\ntrue\nfalse\n' > "$work/l"
if CHEAP_CHECKS_LIST="$work/l" "$here/run-cheap-checks.sh" > "$work/out" 2>&1; then bad "the runner passed with a failing command"; else ok "the runner fails when a command fails"; fi
out_has "1 of 2 failed"
if [ "$(CHEAP_CHECKS_LIST="$work/l" "$here/run-cheap-checks.sh" --list)" = "$(printf 'true\nfalse')" ]; then ok "--list prints the commands"; else bad "--list output"; fi
# a missing or empty list is a failure, not "all 0 passed" (#2889)
: > "$work/empty.list"; printf '# only a comment\n\n' > "$work/comments.list"
for lst in "$work/no-such.list" "$work/empty.list" "$work/comments.list"; do
  if CHEAP_CHECKS_LIST="$lst" "$here/run-cheap-checks.sh" > "$work/out" 2>&1; then bad "the runner passed on $(basename "$lst")"; else ok "the runner fails on $(basename "$lst")"; fi
  if grep -q "all 0 passed" "$work/out"; then bad "the runner said 'all 0 passed' on $(basename "$lst")"; else ok "no 'all 0 passed' for $(basename "$lst")"; fi
  if CHEAP_CHECKS_LIST="$lst" "$here/run-cheap-checks.sh" --list > "$work/out" 2>&1; then bad "--list passed on $(basename "$lst")"; else ok "--list fails on $(basename "$lst")"; fi
done
exit "$fails"
