#!/usr/bin/env bash
# Tests for proto/scripts/gate-scope (#3115): which change needs the Rust steps of the gate. Each case builds a throwaway git
# repository with a base commit and one more commit, then asks gate-scope about the difference. Nothing here builds, uses the
# network or touches the real repository.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
scope="$here/gate-scope"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-gate-scope-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }

# a repository whose base commit has a Rust test that names one client file, as the real tests do
repo="$work/repo"
mkdir -p "$repo/proto/klatch/tests" "$repo/clients/python" "$repo/changelog.d" "$repo/experiments/coordbench" "$repo/.github/workflows"
(
  cd "$repo" && git init -q . && git config user.email t@example.invalid && git config user.name t
  printf '%s\n' 'fn t() { read("clients/python/klatch_client.py"); }' > proto/klatch/tests/client.rs
  : > clients/python/klatch_client.py
  : > clients/python/other.py
  : > INTEGRATION.md
  git add -A && git commit -q -m base
)
base="$(git -C "$repo" rev-parse HEAD)"

# change <path...>: commit those files on top of the base, then reset to the base for the next case
verdict() {
  local f
  (cd "$repo" && git reset -q --hard "$base" && for f in "$@"; do mkdir -p "$(dirname "$f")"; echo "x$RANDOM" >> "$f"; done && git add -A && git commit -q -m change)
  "$scope" --repo "$repo" --base "$base"
}
want() { # want <yes|no> <label> <path...>
  local expect="$1" label="$2" out
  shift 2
  out="$(verdict "$@")"
  case "$out" in
    "rust: $expect"*) ok "$label: $out" ;;
    *) bad "$label: wanted rust: $expect, got: $out" ;;
  esac
}

want no  "a changelog fragment alone needs no Rust step" changelog.d/1-x.added.md
want no  "a coordbench Python file alone needs no Rust step" experiments/coordbench/new_test.py
want no  "a client file no Rust test names needs no Rust step" clients/python/other.py
want yes "a client file a Rust test names needs the Rust steps" clients/python/klatch_client.py
want yes "a Rust source file needs the Rust steps" proto/klatch/src/lib.rs
want yes "a file under proto/ that is not Rust still needs them" proto/scripts/gate
want yes "a workflow file needs the Rust steps" .github/workflows/ci.yml
want yes "a top-level document needs the Rust steps (tests read them)" INTEGRATION.md
want yes "a new top-level file needs the Rust steps (a hygiene test lists them)" NEWFILE.md
want yes "a manifest needs the Rust steps" proto/Cargo.lock
want yes "one Rust file among docs needs the Rust steps" changelog.d/2-y.fixed.md proto/klatch/src/a.rs
want no  "two independent files need none" changelog.d/3-z.changed.md experiments/coordbench/b.py

# the reason names the file that decided it
out="$(verdict changelog.d/4-w.added.md INTEGRATION.md)"
if printf '%s' "$out" | grep -q "INTEGRATION.md"; then ok "the answer names the deciding file"; else bad "no file named: $out"; fi

# --full and GATE_FULL=1 always want the Rust steps
(cd "$repo" && git reset -q --hard "$base" && mkdir -p changelog.d && echo x >> changelog.d/f.md && git add -A && git commit -q -m c)
out="$("$scope" --repo "$repo" --base "$base" --full)"
case "$out" in "rust: yes"*"full"*) ok "--full asks for every step: $out" ;; *) bad "--full: $out" ;; esac
out="$(GATE_FULL=1 "$scope" --repo "$repo" --base "$base")"
case "$out" in "rust: yes"*"full"*) ok "GATE_FULL=1 asks for every step: $out" ;; *) bad "GATE_FULL: $out" ;; esac

# anything it cannot classify is a full run, never a skip
out="$("$scope" --repo "$work/not-a-repo" --base "$base")"
case "$out" in "rust: yes"*) ok "a directory that is not a repository gets a full run: $out" ;; *) bad "no repo: $out" ;; esac
out="$("$scope" --repo "$repo" --base "no-such-ref")"
case "$out" in "rust: yes"*) ok "a base that does not exist gets a full run: $out" ;; *) bad "bad base: $out" ;; esac
out="$("$scope" --repo "$repo" --base "$(git -C "$repo" rev-parse HEAD)")"
case "$out" in "rust: yes"*) ok "no difference at all gets a full run: $out" ;; *) bad "empty diff: $out" ;; esac

# with no --base the default is the merge base with origin/main, and a repository without it gets a full run
out="$("$scope" --repo "$repo")"
case "$out" in "rust: yes"*) ok "no origin/main to compare with gets a full run: $out" ;; *) bad "no default base: $out" ;; esac

if [ "$fails" -eq 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
