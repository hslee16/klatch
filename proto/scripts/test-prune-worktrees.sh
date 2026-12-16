#!/usr/bin/env bash
# Tests for proto/scripts/prune-worktrees (#2968). Every repository is a throwaway one in a temp dir; nothing here touches
# the real checkout or the network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
prune="$here/prune-worktrees"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-prune-test.XXXXXX")"
work="$(cd "$work" && pwd -P)"
holder=""
# shellcheck disable=SC2329
cleanup() {
  [ -z "$holder" ] || { kill -9 "$holder" 2> /dev/null; wait "$holder" 2> /dev/null; }
  rm -rf "$work"
}
trap cleanup EXIT
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR
export GIT_CONFIG_GLOBAL="$work/gitconfig" GIT_CONFIG_NOSYSTEM=1
git config --global user.name test
git config --global user.email test@example.invalid
git config --global init.defaultBranch main
fails=0
ok() { echo "ok: $1"; }
bad() { echo "FAIL: $1"; fails=$((fails + 1)); }

# a repository with a space in its path, a local origin, and worktrees under .claude/worktrees
git init -q --bare "$work/origin.git"
git clone -q "$work/origin.git" "$work/main checkout" 2> /dev/null
main="$work/main checkout"
trees="$main/.claude/worktrees"
printf '%s\n' target/ node_modules/ __pycache__/ dist/ '*.pyc' .env mytarget/ .claude/ > "$main/.gitignore"
git -C "$main" add .gitignore
git -C "$main" commit -qm one
echo one > "$main/file"
git -C "$main" add file
git -C "$main" commit -qm two
# publish: move the throwaway origin's main to this repository's HEAD
publish() { git -C "$1" push -q origin HEAD:refs/heads/main; }
publish "$main"
add() { git -C "$main" worktree add -q -b "b-$1" "$trees/$1" > /dev/null; }
for n in merged build locked busy busy10 named dirty untracked unmerged secret lookalike self; do add "$n"; done
mkdir -p "$trees/build/target/debug" "$trees/build/web/node_modules" "$trees/build/web/dist" "$trees/build/py/__pycache__"
echo x > "$trees/build/web/kept"; echo x > "$trees/build/py/kept"
git -C "$trees/build" add web/kept py/kept
git -C "$trees/build" commit -qm kept
publish "$trees/build"
echo x > "$trees/build/target/debug/bin"; echo x > "$trees/build/web/node_modules/m"; echo x > "$trees/build/web/dist/d"
echo x > "$trees/build/py/__pycache__/a.pyc"; echo x > "$trees/build/stray.pyc"
git -C "$main" worktree lock "$trees/locked"
echo two > "$trees/dirty/file"
echo x > "$trees/untracked/new"
git -C "$trees/unmerged" commit -q --allow-empty -m ahead
echo x > "$trees/secret/.env"
mkdir "$trees/lookalike/mytarget"; echo x > "$trees/lookalike/mytarget/notes"
mkdir "$trees/plain"

# run DIR [ARGS...]: run the script from DIR; sets $out and $rc
run() { local from="$1"; shift; out="$(cd "$from" && "$prune" "$@" 2>&1)"; rc=$?; }
line() { grep -qxF -- "$1" <<< "$out"; }
expect() { if line "$1"; then ok "$2"; else bad "$2: no line '$1' in: $out"; fi; }
present() { local n; for n in "$@"; do [ -e "$trees/$n" ] || return 1; done; }
all=(merged build locked busy busy10 named dirty untracked unmerged secret lookalike self plain)

# part 1: arguments
usage() { if [ "$rc" -eq 2 ] && grep -q '^usage:' <<< "$out"; then ok "'$1' is a usage error"; else bad "'$1': rc=$rc $out"; fi; }
run "$main" --force; usage "--force"
run "$main" --apply extra; usage "--apply extra"
run "$main" --apply --apply; usage "--apply --apply"
run "$main" -n; usage "-n"
run "$main" ""; usage "an empty argument"
if present "${all[@]}"; then ok "a usage error removes nothing"; else bad "a usage error removed a worktree"; fi
run "$work"
if [ "$rc" -eq 1 ]; then ok "outside a repository it fails"; else bad "outside a repository: rc=$rc $out"; fi

# part 2: lsof or ps that cannot be read keeps everything
mkdir "$work/stub"
for tool in lsof ps; do
  for how in "exit 1" "exit 0" "echo p1; echo n/; exit 1" "echo p1; echo n/"; do
    printf '#!/bin/sh\n%s\n' "$how" > "$work/stub/$tool"; chmod +x "$work/stub/$tool"
    PATH="$work/stub:$PATH" run "$main" --apply
    if present "${all[@]}" && line "keep   merged: cannot tell what is in use ($tool cannot be read)" && line "removable: 0"; then
      ok "$tool '$how' keeps everything"
    else bad "$tool '$how': rc=$rc $out"; fi
    rm "$work/stub/$tool"
  done
done

# part 3: the dry run, with one process working in busy10 and naming a path in named
mkfifo "$work/ready" "$work/go"
( cd "$trees/busy10" && exec bash -c 'echo up > "$1"; read -r _ < "$2"' _ "$work/ready" "$work/go" "$trees/named" ) &
holder=$!
read -r _ < "$work/ready"
git -C "$main" config status.showUntrackedFiles no
run "$trees/self"
if [ "$rc" -eq 0 ]; then ok "the dry run exits 0 from a worktree"; else bad "dry run: rc=$rc $out"; fi
expect "remove merged" "a merged, clean, idle worktree is removable"
expect "remove build" "ignored build output does not keep a worktree"
expect "remove busy" "a process in busy10 does not mark busy"
expect "keep   busy10: in use" "a working directory marks a worktree in use"
expect "keep   named: in use" "a command line marks a worktree in use"
expect "keep   locked: locked" "a locked worktree is kept (path with a space)"
expect "keep   dirty: uncommitted changes" "a modified file keeps it"
expect "keep   untracked: uncommitted changes" "an untracked file keeps it, whatever status.showUntrackedFiles says"
expect "keep   unmerged: not merged" "an unmerged commit keeps it"
expect "keep   secret: other ignored files" "another ignored file keeps it"
expect "keep   lookalike: other ignored files" "a name that only ends like build output keeps it"
expect "keep   self: the current worktree" "the worktree it runs from is kept"
expect "keep   plain: not a worktree" "a plain directory is not a worktree"
expect "removable: 3" "the count"
if present "${all[@]}"; then ok "the dry run removes nothing"; else bad "the dry run removed a worktree"; fi
mkdir "$trees/self/web"
run "$trees/self/web"
expect "keep   self: the current worktree" "a subdirectory of the current worktree counts too"
rmdir "$trees/self/web"

# part 4: the worktree that holds the script is kept, run from elsewhere
mkdir "$trees/self/target"
cp "$prune" "$trees/self/target/prune-worktrees" 2> /dev/null
out="$(cd "$main" && "$trees/self/target/prune-worktrees" 2>&1)"
expect "keep   self: the current worktree" "the worktree holding the script is kept"

# part 5: --apply
run "$trees/self" --apply
if [ "$rc" -eq 0 ]; then ok "--apply exits 0"; else bad "--apply: rc=$rc $out"; fi
if ! present merged && ! present build && ! present busy; then ok "--apply removes the removable"; else bad "not removed: $out"; fi
if present locked busy10 named dirty untracked unmerged secret lookalike self plain; then
  ok "--apply keeps the rest"
else bad "removed too much: $out"; fi
if git -C "$main" rev-parse -q --verify b-merged > /dev/null && git -C "$main" rev-parse -q --verify b-build > /dev/null; then
  ok "branches are kept"
else bad "a branch was deleted"; fi

# part 6: a removal that git refuses is reported; a failing git status keeps the worktree
add stuck
real_git="$(command -v git)"
stub_git() { # PATTERN: the git stub fails for commands matching it
  printf '#!/bin/sh\ncase "$*" in %s) exit 1 ;; esac\nexec "%s" "$@"\n' "$1" "$real_git" > "$work/stub/git"
  chmod +x "$work/stub/git"
}
stub_git '*"worktree remove"*'
PATH="$work/stub:$PATH" run "$main" --apply
if [ "$rc" -eq 1 ] && present stuck && line "failed stuck"; then ok "a refused removal is reported and exits 1"; else bad "refused: rc=$rc $out"; fi
stub_git '*stuck\ status\ *'
PATH="$work/stub:$PATH" run "$main"
expect "keep   stuck: git status failed" "a failing git status keeps it"
rm "$work/stub/git"

echo release > "$work/go"; wait "$holder"; holder=""
if [ "$fails" -eq 0 ]; then echo "all prune-worktrees tests passed"; else echo "$fails prune-worktrees test(s) failed"; exit 1; fi
