#!/usr/bin/env bash
# proto/scripts/ci-replay (#3114) on made-up merged pull requests and red runs: no network, no git history.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1"; fails=$((fails + 1)); }
has() { if grep -qF -- "$2" "$work/out"; then ok "$1"; else bad "$1: $(cat "$work/out")"; fi; }

# the fake scope: head m1 is a document change (skips everything it can), head m2 a Rust change
cat > "$work/scope" <<'S'
#!/usr/bin/env bash
mode=rust head=""
while [ $# -gt 0 ]; do
  case "$1" in --tools) mode=tools ;; --suites) mode=suites ;; --head) head="$2"; shift ;; --base | --repo) shift ;; esac
  shift
done
case "$head:$mode" in
  m1:rust) echo "rust: no (doc)" ;; m1:tools) echo "tools: no (doc)" ;; m1:suites) echo "suites: skip bench typescript (doc)" ;;
  *:rust) echo "rust: yes (code)" ;; *:tools) echo "tools: yes (code)" ;; *) echo "suites: all (code)" ;;
esac
S
chmod +x "$work/scope"
cat > "$work/data.json" <<'D'
{"prs": [
  {"number": 11, "merged_at": "2030-01-02T00:00:00Z", "merge": "m1"},
  {"number": 12, "merged_at": "2030-01-03T00:00:00Z", "merge": "m2"}],
 "runs": [
  {"workflow": "ci", "sha": "m1", "created_at": "2030-01-02T00:01:00Z", "url": "u1", "failed_jobs": ["shard 2/3", "test (ubuntu-latest)"]},
  {"workflow": "ci", "sha": "m2", "created_at": "2030-01-03T00:01:00Z", "url": "u2", "failed_jobs": ["lint (ubuntu-latest)"]},
  {"workflow": "nightly", "sha": "zz", "created_at": "2030-01-05T00:00:00Z", "url": "u3", "failed_jobs": ["gate"]},
  {"workflow": "nightly", "sha": "yy", "created_at": "2030-02-01T00:00:00Z", "url": "u4", "failed_jobs": ["gate"]}]}
D
CI_REPLAY_SCOPE="$work/scope" python3 -I "$here/ci-replay" --data "$work/data.json" > "$work/out" 2>&1 || bad "ci-replay exits 0: $(cat "$work/out")"
has "the sample and its dates" "2 merged pull requests, 2030-01-02 to 2030-01-03"
has "Rust skips are counted" "| Rust (lint, shards, extras) | 1 |"
has "script test skips are counted" "| script tests of proto/scripts | 1 |"
has "suite skips are counted" "| bench scenarios | 1 |"
has "a suite nothing skipped shows zero" "| coordbench tests | 0 |"
has "a red main run of a PR that skipped the failed job is an escape" "ESCAPE #11 skipped Rust, shard 2/3 failed on main: u1"
if grep -q "ESCAPE #12" "$work/out"; then bad "a PR that ran the job is no escape"; else ok "a PR that ran the job is no escape"; fi
has "a nightly failure lists the skipping PRs of the week before, to be read" "nightly red 2030-01-05 (gate): read by hand, skipped Rust in the 7 days before: #11: u3"
has "a nightly failure with no skipping PR in the window says so" "nightly red 2030-02-01 (gate): read by hand, skipped Rust in the 7 days before: none: u4"
has "red runs are counted by failed job" "| shard | 1 |"
[ "$fails" -eq 0 ] || { echo "$fails ci-replay test(s) failed"; exit 1; }
echo "all ci-replay tests passed"
