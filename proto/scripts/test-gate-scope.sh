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
  mkdir -p proto/scripts && printf '%s\n' 'mkdir -p r/proto/klatch/src/gateway; echo x > r/proto/klatch/src/gateway/mod.rs; cat READ-BY-A-SCRIPT.md' > proto/scripts/test-names-a-rust-file.sh
  printf '%s\n' 'see INTEGRATION.md' > proto/scripts/NOTES.md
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
if grep -q "INTEGRATION.md" <<< "$out"; then ok "the answer names the deciding file"; else bad "no file named: $out"; fi

# --tools (#3115): may the script tests of proto/scripts (shell and Python tools that never build klatch) be skipped? Only when
# no file is under a root the tools read (scripts, install, release, workflows, manifests) and no script names it.
tverdict() {
  local f
  (cd "$repo" && git reset -q --hard "$base" && for f in "$@"; do mkdir -p "$(dirname "$f")"; echo "x$RANDOM" >> "$f"; done && git add -A && git commit -q -m c)
  "$scope" --repo "$repo" --base "$base" --tools
}
twant() { # twant <yes|no> <label> <path...>
  local expect="$1" label="$2" out
  shift 2
  out="$(tverdict "$@")"
  case "$out" in
    "tools: $expect"*) ok "tools, $label: $out" ;;
    *) bad "tools, $label: wanted tools: $expect, got: $out" ;;
  esac
}
twant no  "a Rust source of a crate alone" proto/klatch/src/a.rs
twant no  "a Rust test of a crate alone" proto/klatch/tests/new_test.rs
twant no  "a fragment, a design item and a note" changelog.d/5-a.fixed.md design/items/5-a.md research/notes/5-a.md
twant no  "a Rust source with a fragment" proto/klatch/src/b.rs changelog.d/6-a.fixed.md
twant yes "a script under proto/scripts" proto/scripts/gate
twant yes "a Rust source among a script change" proto/klatch/src/a.rs proto/scripts/gate-scope
twant yes "a release check" release/check-x.sh
twant yes "a workflow" .github/workflows/ci.yml
twant yes "an install script" install/install.sh
twant no  "a top-level document no script names (a note that only mentions it does not count)" INTEGRATION.md
twant yes "a top-level document a script names" READ-BY-A-SCRIPT.md
twant no  "a client file no script names" clients/python/other.py
twant no  "a coordbench file" experiments/coordbench/new_test.py
twant yes "a codescene component file" .codescene/components.json
twant yes "a manifest of a crate" proto/klatch/Cargo.toml
twant yes "a Rust source that a script names" proto/klatch/src/gateway/mod.rs
out="$("$scope" --repo "$repo" --base "$base" --tools --full)"
case "$out" in "tools: yes"*) ok "--tools with --full asks for every test: $out" ;; *) bad "tools --full: $out" ;; esac
out="$("$scope" --repo "$work/not-a-repo" --base "$base" --tools)"
case "$out" in "tools: yes"*) ok "--tools without a repository asks for every test: $out" ;; *) bad "tools no repo: $out" ;; esac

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

# the gate's klatch test steps use the workspace's feature resolution, so they reuse what the workspace tests built: `cargo test
# -p klatch` without features resolves differently and compiles klatch and its test harness a second time (#3342)
narrow="$(grep -E '^rust_step .*cargo test -p klatch( |$)' "$here/gate")"
if [ -z "$narrow" ]; then ok "no gate step compiles klatch's tests under a second feature set"; else bad "second feature set: $narrow"; fi

# --suites (#3113): when the Rust steps are skipped, which of the suites can the change reach?
# release/suite-map.list says; a path it has no rule for runs them all.
mapfile_src="$here/../../release/suite-map.list"
(
  cd "$repo" && git reset -q --hard "$base" && mkdir -p release clients/typescript clients/python experiments/coordbench experiments/adoption \
    && cp "$mapfile_src" release/suite-map.list && printf '%s\n' 'open("NAMED-note.md")' > experiments/coordbench/reads.py \
    && printf '%s\n' 'open("PY-note.md")' > clients/python/reads.py && printf '%s\n' 'cat EXP-note.md' > experiments/adoption/reads.sh \
    && git add -A && git commit -q -m map
)
base="$(git -C "$repo" rev-parse HEAD)"
suites() { # suites <label> <wanted first words> <path...>
  local label="$1" expect="$2" out f
  shift 2
  out="$( (cd "$repo" && git reset -q --hard "$base" && for f in "$@"; do mkdir -p "$(dirname "$f")"; echo "x$RANDOM" >> "$f"; done && git add -A && git commit -q -m change) && "$scope" --repo "$repo" --base "$base" --suites)"
  case "$out" in
    "$expect ("*) ok "$label: $out" ;;
    *) bad "$label: wanted $expect, got: $out" ;;
  esac
}
suites "a changelog fragment reaches no suite" "suites: skip bench coordbench typescript python experiments" changelog.d/5-a.added.md
suites "a research note reaches no suite" "suites: skip bench coordbench typescript python experiments" research/notes/a.md
suites "a coordbench file runs coordbench and the experiment tests, which import it" "suites: skip bench typescript python" experiments/coordbench/b.py
suites "another experiment runs the experiment tests" "suites: skip bench typescript python" experiments/adoption/a.py
suites "a design item runs coordbench, which scans design/" "suites: skip bench typescript python experiments" design/items/1-a.md
suites "a TypeScript client file runs the TypeScript tests" "suites: skip bench coordbench python experiments" clients/typescript/a.ts
suites "a Python client file runs the Python client tests" "suites: skip bench experiments" clients/python/a.py
suites "a file coordbench names runs coordbench" "suites: skip bench typescript python experiments" research/NAMED-note.md
suites "a file the Python client names runs its tests" "suites: skip bench coordbench typescript experiments" research/PY-note.md
suites "a file an experiment test names runs the experiment tests" "suites: skip bench coordbench typescript python" research/EXP-note.md
suites "a path with no rule runs everything" "suites: all" newdir/a.txt
suites "a top-level file runs everything" "suites: all" INTEGRATION.md
suites "a Rust file runs everything" "suites: all" changelog.d/6-b.added.md proto/klatch/src/a.rs
(cd "$repo" && git reset -q --hard "$base" && git rm -q release/suite-map.list && git commit -q -m nomap)
out="$("$scope" --repo "$repo" --base "$base" --suites)"
case "$out" in "suites: all ("*) ok "without the map everything runs" ;; *) bad "no map: $out" ;; esac
# the guard: every tracked file of this repository matches a rule of the map
out="$("$scope" --unmapped)"; rc=$?
if [ "$rc" -eq 0 ] && [ -z "$out" ]; then ok "every tracked file has a rule in release/suite-map.list"; else bad "unmapped files (rc=$rc): $out"; fi
(cd "$repo" && git reset -q --hard "$base" && mkdir -p newdir && : > newdir/a.txt && git add -A && git commit -q -m new)
out="$("$scope" --repo "$repo" --unmapped)"; rc=$?
if [ "$rc" -eq 1 ] && [ "$out" = newdir/a.txt ]; then ok "a tracked file with no rule is named and fails"; else bad "unmapped new file (rc=$rc): $out"; fi

# --gate-scripts (#3496): did the change touch the gate or a script its own tests (test-scripts.sh) exercise? Then the gate runs
# them. "Gate script": gate, gate-scope, lowload.sh, test-scripts.sh, and anything under proto/scripts or release/ that
# test-scripts.sh names.
g="$work/g"
mkdir -p "$g/proto/scripts" "$g/release"
(
  cd "$g" && git init -q . && git config user.email t@example.invalid && git config user.name t
  # shellcheck disable=SC2016
  printf '%s\n' '"$here/mutants" --x; cp release/run-test-clock.sh "$work"' > proto/scripts/test-scripts.sh
  : > proto/scripts/mutants; : > proto/scripts/mutants-two-stage; : > proto/scripts/gate; : > release/run-test-clock.sh
  git add -A && git commit -q -m base
)
gbase="$(git -C "$g" rev-parse HEAD)"
gwant() { # gwant <yes|no> <label> <path...>
  local expect="$1" label="$2" out f
  shift 2
  out="$( (cd "$g" && git reset -q --hard "$gbase" && for f in "$@"; do mkdir -p "$(dirname "$f")"; echo "x$RANDOM" >> "$f"; done && git add -A && git commit -q -m c) && "$scope" --repo "$g" --base "$gbase" --gate-scripts)"
  case "$out" in
    "gate-scripts: $expect ("*) ok "gate scripts, $label: $out" ;;
    *) bad "gate scripts, $label: wanted $expect, got: $out" ;;
  esac
}
gwant yes "the gate" proto/scripts/gate
gwant yes "gate-scope" proto/scripts/gate-scope
gwant yes "the load helper" proto/scripts/lowload.sh
gwant yes "the tests themselves" proto/scripts/test-scripts.sh
gwant yes "a script the tests run (the #3457 case)" proto/scripts/mutants
gwant yes "a release script the tests name" release/run-test-clock.sh
gwant yes "one of them among other files" changelog.d/1.md proto/scripts/mutants
gwant no  "a script whose name only starts like a named one" proto/scripts/mutants-two-stage
gwant no  "another proto/scripts tool" proto/scripts/team
gwant no  "another release file" release/check-x.sh
gwant no  "a Markdown file beside the scripts" proto/scripts/NOTES.md
gwant no  "a Rust source and a fragment" proto/klatch/src/a.rs changelog.d/2.md
gwant no  "a file of the same name elsewhere" experiments/mutants
(cd "$g" && git reset -q --hard "$gbase" && git rm -q proto/scripts/mutants && git commit -q -m rm)
out="$("$scope" --repo "$g" --base "$gbase" --gate-scripts)"
case "$out" in "gate-scripts: yes ("*) ok "gate scripts, a removed script counts: $out" ;; *) bad "gate scripts removed: $out" ;; esac
out="$("$scope" --repo "$g" --base "$(git -C "$g" rev-parse HEAD)" --gate-scripts --full)"
case "$out" in "gate-scripts: no ("*) ok "gate scripts, no difference (the nightly on main, which runs them itself): $out" ;; *) bad "gate scripts empty diff: $out" ;; esac
out="$("$scope" --repo "$work/not-a-repo" --base "$gbase" --gate-scripts)"
case "$out" in "gate-scripts: yes ("*) ok "gate scripts, anything unclear runs them: $out" ;; *) bad "gate scripts no repo: $out" ;; esac

if [ "$fails" -eq 0 ]; then echo "all passed"; else echo "$fails failed"; exit 1; fi
