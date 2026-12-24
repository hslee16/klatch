#!/usr/bin/env bash
# Tests for proto/scripts/project-history (#2307) and project-history-links (#2319). relore, relored, curl, security and
# createdb are FAKES that log how they were called; the links step also gets a fake relore package and a throwaway git
# repository. No network, no database, no keychain.
# the ok/bad one-liners and the trap handler are the house test style
# shellcheck disable=SC2015,SC2329
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
ph="${PROJECT_HISTORY_TEST_SCRIPT:-$here/project-history}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-history-test.XXXXXX")"
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }
home="$work/home"; bin="$home/venv/bin"; shim="$work/shim"; log="$work/log"
mkdir -p "$bin" "$shim"
cleanup() { [ -f "$home/serve.pid" ] && kill -9 "$(cat "$home/serve.pid")" 2> /dev/null; rm -rf "$work"; }
trap cleanup EXIT

cat > "$bin/relore" <<'SH'
#!/bin/sh
echo "relore $* | api=${RELORE_API:-} repo=${RELORE_REPO:-}" >> "$FAKE_LOG"
SH
cat > "$bin/relored" <<'SH'
#!/bin/bash
echo "relored $* | gh=${GITHUB_TOKEN:-} ro=${RELORE_GITHUB_TOKEN:-} db=${RELORE_DATABASE_URL:-} clones=${RELORE_CLONE_ROOT:-}" >> "$FAKE_LOG"
if [ "$1" = serve ]; then : > "$FAKE_UP"; exec -a relored-serve sleep 30; fi
[ "${RELORE_GITHUB_TOKEN:-}" != github_pat_bad ]
SH
cat > "$bin/python" <<'SH'
#!/bin/sh
echo "python $* | gh=${GITHUB_TOKEN:-} ro=${RELORE_GITHUB_TOKEN:-} db=${RELORE_DATABASE_URL:-}" >> "$FAKE_LOG"
SH
cat > "$shim/curl" <<'SH'
#!/bin/sh
[ -e "$FAKE_UP" ]
SH
cat > "$shim/security" <<'SH'
#!/bin/sh
[ -n "$FAKE_KEYCHAIN" ] && { echo "$FAKE_KEYCHAIN"; exit 0; }
exit 44
SH
chmod +x "$bin/relore" "$bin/relored" "$bin/python" "$shim/curl" "$shim/security"

run() { # args...; FAKE_KEYCHAIN from the caller
  : > "$log"
  env PATH="$shim:$PATH" KLATCH_RELORE_HOME="$home" FAKE_LOG="$log" FAKE_UP="$work/up" FAKE_KEYCHAIN="${FAKE_KEYCHAIN:-}" \
    GITHUB_TOKEN=broad-token RELORE_API=https://elsewhere.invalid "$ph" "$@" > "$work/out" 2>&1
}
has() { grep -F -- "$1" "$log" > /dev/null; }

run search "claim lapse"; rc=$?
[ "$rc" = 0 ] && has 'relore search claim lapse | api=http://127.0.0.1:8765 repo=hslee16/klatch' \
  && ok "a query goes to the loopback daemon, whatever RELORE_API says" || bad "loopback query (rc=$rc)"
has 'relored serve --port 8765 --host 127.0.0.1' && ok "a query starts the daemon on loopback when it is down" || bad "autostart"
has 'serve --port 8765 --host 127.0.0.1 | gh= ro= ' && ok "serve gets no GitHub token" || bad "serve token"
run thread 12
! has 'relored serve' && has 'relore thread 12' && ok "a running daemon is not started again" || bad "second start"

for bad_api in "--api https://x.invalid" "--api=https://x.invalid" "--ap https://x.invalid"; do
  # shellcheck disable=SC2086
  run search q $bad_api; rc=$?
  [ "$rc" = 2 ] && ! has 'relore search' && ok "refused: $bad_api" || bad "not refused: $bad_api (rc=$rc)"
done
run frobnicate; rc=$?
[ "$rc" = 2 ] && ! has 'relore ' && ok "an unknown verb is refused" || bad "unknown verb (rc=$rc)"

FAKE_KEYCHAIN="" run refresh; rc=$?
[ "$rc" = 4 ] && ! has 'relored ' && grep -F 'project-history token' "$work/out" > /dev/null \
  && ok "refresh without a token stops and says how to store one; GITHUB_TOKEN is not borrowed" || bad "no token (rc=$rc)"

FAKE_KEYCHAIN=read-only-token run refresh; rc=$?
[ "$rc" = 0 ] && has 'relored backfill --repo hslee16/klatch --no-graphql --no-authority | gh= ro=read-only-token db=postgresql+psycopg://localhost/klatch_relore' \
  && ok "the first refresh backfills over REST only, with the read-only token only" || bad "backfill (rc=$rc)"
has 'relored clone --repo hslee16/klatch' && has "clones=$home/clones" && ok "refresh updates the working clone" || bad "clone"
links_call="project-history-links --repo hslee16/klatch --clone $home/clones/hslee16__klatch | gh= ro= db=postgresql+psycopg://localhost/klatch_relore"
has "$links_call" && [ "$(grep -n 'relored clone' "$log" | cut -d: -f1)" -lt "$(grep -n 'project-history-links' "$log" | cut -d: -f1)" ] \
  && ok "refresh links pull requests from the updated clone, with no token" || bad "refresh links"
run links; rc=$?
[ "$rc" = 0 ] && has "$links_call" && ! has 'relored ' && ok "links runs alone and needs no token" || bad "links verb (rc=$rc)"
FAKE_KEYCHAIN=read-only-token run refresh
has 'relored poll --repo hslee16/klatch --once' && ! has 'backfill' && ok "a later refresh polls instead" || bad "poll"

pid="$(cat "$home/serve.pid" 2> /dev/null)"
run down; rc=$?
[ "$rc" = 0 ] && [ -n "$pid" ] && [ ! -e "$home/serve.pid" ] && ! kill -0 "$pid" 2> /dev/null \
  && ok "down stops the daemon and removes the pid file" || bad "down (rc=$rc)"

# --- links (#2319): the changed files and commits of merged pull requests, read from the clone's own merge commits.
fake="$work/fakepkg"; mkdir -p "$fake/relore/store" "$fake/relore/ingest"
: > "$fake/relore/__init__.py"; : > "$fake/relore/store/__init__.py"; : > "$fake/relore/ingest/__init__.py"
cat > "$fake/relore/store/dialect.py" <<'PY'
import contextlib


class Engine:
    @contextlib.contextmanager
    def begin(self):
        yield None

    connect = begin


def make_engine(url):
    return Engine()
PY
cat > "$fake/relore/store/repository.py" <<'PY'
import json
import os

STATE = os.environ["FAKE_INDEX"]


def _load():
    with open(STATE) as handle:
        return json.load(handle)


def merged_pr_numbers(conn, repo):
    return _load()["merged"]


def staged_object_ids(conn, repo, kind):
    assert kind == "pr_details"
    return set(_load()["staged"])


def stage_raw(conn, repo, rows):
    state = _load()
    for row in rows:
        state["staged"][str(row["thread_number"])] = row
    with open(STATE, "w") as handle:
        json.dump(state, handle, default=str)


def get_authority(conn, repo):
    return {}
PY
cat > "$fake/relore/ingest/index_thread.py" <<'PY'
import os


def derive_thread(conn, repo, number, *, authority=None):
    with open(os.environ["FAKE_INDEX"] + ".derived", "a") as handle:
        handle.write(f"{number}\n")
PY

src="$work/src"
g() { git -C "$src" -c user.name=t -c user.email=t@t.invalid -c commit.gpgsign=false -c core.hooksPath=/dev/null "$@"; }
put() { mkdir -p "$(dirname "$src/$1")"; printf '%s\n' "$2" > "$src/$1"; g add -A; g commit -qm "${3:-change $1}"; }
git init -q -b main "$src"
put gate "one"; put old-name "$(seq 1 40)"; put doomed "x"
# PR 7: add, modify, rename, delete, a path with a space; its branch also merges main, whose file is not the PR's
g switch -qc seven
put gate "two" "seven: gate (#999)"
g mv old-name new-name; g commit -qm "seven: rename"
g rm -q doomed; g commit -qm "seven: delete"
put "dir/a file" "y" "seven: add"
# a merge subject that is not on main's first parent names no pull request of main
g switch -qc inner; put inner-file "i" "inner work"; g switch -q seven
g merge -q --no-ff inner -m "Merge pull request #8 from o/inner"
g switch -q main; put main-only "m"
g switch -q seven; g merge -q --no-ff main -m "Merge main into seven"
g switch -q main; g merge -q --no-ff seven -m "Merge pull request #7 from o/seven"
# 12 merged on main, but the index does not know it as a merged pull request
g switch -qc twelve; put twelve-file "t"; g switch -q main; g merge -q --no-ff twelve -m "Merge pull request #12 from o/twelve"

index="$work/index.json"
printf '{"merged": [7, 8, 9], "staged": {}}\n' > "$index"
links() {
  env PYTHONPATH="$fake" PYTHONDONTWRITEBYTECODE=1 FAKE_INDEX="$index" RELORE_DATABASE_URL=fake:// \
    python3 "$here/project-history-links" --repo o/r --clone "${1:-$src}" > "$work/out" 2>&1
}
staged() { # python expression over s (the staged rows by number)
  python3 -I -c 'import json,sys; s=json.load(open(sys.argv[1]))["staged"]; sys.exit(0 if eval(sys.argv[2]) else 1)' "$index" "$1" 2> /dev/null
}
node='s["7"]["payload"]'

links; rc=$?
[ "$rc" = 0 ] && staged 'list(s) == ["7"] and s["7"]["object_type"] == "pr_details" and s["7"]["object_id"] == "7"' \
  && ok "only a merged pull request with its merge on main's first parent is staged" || bad "staged set (rc=$rc)"
staged "{(f['path'], f['changeType']) for f in ${node}['files']['nodes']} == {('gate','MODIFIED'), ('new-name','RENAMED'), ('doomed','DELETED'), ('dir/a file','ADDED'), ('inner-file','ADDED')}" \
  && ok "the changed files are what the merge brought to main" || bad "files"
staged "${node}['changedFiles'] == 5 == ${node}['files']['totalCount']" && ok "the file count is recorded" || bad "count"
want="$({ g log --format=%H 'main^1^1..main^1^2'; g rev-parse 'main^1'; } | sed "s/.*/'&',/" | tr -d '\n')"
staged "{c['commit']['oid'] for c in ${node}['commits']['nodes']} == {$want}" \
  && ok "the commits are the branch's and the merge itself" || bad "commits"
staged "'seven: gate (#999)' in [c['commit']['messageHeadline'] for c in ${node}['commits']['nodes']]" \
  && ok "each commit carries its subject" || bad "subjects"
[ "$(cat "$index.derived")" = 7 ] && ok "a staged pull request is derived again" || bad "derive"
grep -F 'linked 1 pull request' "$work/out" > /dev/null && grep -F '2 merged ones have no merge commit' "$work/out" > /dev/null \
  && ok "it says what it linked and what it could not" || bad "report: $(cat "$work/out")"

: > "$index.derived"
links; rc=$?
[ "$rc" = 0 ] && [ ! -s "$index.derived" ] && ok "a second run stages and derives nothing" || bad "rerun (rc=$rc)"

links "$work/no-such-clone"; rc=$?
[ "$rc" != 0 ] && grep -F 'no-such-clone' "$work/out" > /dev/null && ok "a missing clone is an error" || bad "missing clone (rc=$rc)"

# --- token: a person's step. The keychain is a file here, `open` and GitHub are fakes.
cat > "$shim/security" <<'SH'
#!/bin/sh
echo "security $*" >> "$FAKE_LOG"
case "$1" in
  find-generic-password) [ -f "$FAKE_STORE" ] && cat "$FAKE_STORE" || exit 44 ;;
  add-generic-password) read -r t; echo "$t" > "$FAKE_STORE" ;;
  delete-generic-password) rm -f "$FAKE_STORE" ;;
esac
SH
cat > "$shim/open" <<'SH'
#!/bin/sh
echo "open $*" >> "$FAKE_LOG"
SH
chmod +x "$shim/open"
store="$work/keychain"
person() { # typed-input, args...
  : > "$log"; local input="$1"; shift
  printf '%s\n' "$input" | env -u CLAUDECODE PATH="$shim:$PATH" KLATCH_RELORE_HOME="$home" FAKE_LOG="$log" FAKE_UP="$work/up" \
    FAKE_STORE="$store" "$ph" "$@" > "$work/out" 2>&1
}

: > "$log"
env CLAUDECODE=1 PATH="$shim:$PATH" KLATCH_RELORE_HOME="$home" FAKE_LOG="$log" FAKE_STORE="$store" "$ph" token > "$work/out" 2>&1; rc=$?
[ "$rc" = 2 ] && [ ! -s "$log" ] && ok "token refuses inside a coding-agent session" || bad "agent token (rc=$rc)"

person github_pat_good token; rc=$?
[ "$rc" = 0 ] && has 'open https://github.com/settings/personal-access-tokens/new?' && has 'issues=read&pull_requests=read' \
  && ok "token opens the creation page with read-only permissions filled in" || bad "open page (rc=$rc)"
has 'security add-generic-password -U -s klatch-relore' && ! cut -d'|' -f1 "$log" | grep -F 'github_pat_good' > /dev/null \
  && ok "the keychain prompts for the token, which is never an argument" || bad "token in arguments"
has 'relored backfill' || has 'relored poll' && ok "token ends with a first refresh" || bad "no refresh after token"
! grep -F 'github_pat_good' "$work/out" > /dev/null && ok "the token is never printed" || bad "token printed"

person unused token; rc=$?
[ "$rc" = 0 ] && ! has 'open ' && ! has 'add-generic-password' && ok "a stored token that works is kept" || bad "rerun (rc=$rc)"

rm -f "$store"
person ghp_classic_broad token; rc=$?
[ "$rc" = 4 ] && [ ! -f "$store" ] && ! has 'relored ' && ok "a classic token is refused and removed" || bad "classic (rc=$rc)"

person github_pat_bad token; rc=$?
[ "$rc" = 4 ] && [ -f "$store" ] && grep -F 'token --replace' "$work/out" > /dev/null \
  && ok "when indexing fails the token is kept and the message says how to replace it" || bad "failed index (rc=$rc)"

person github_pat_good token --replace; rc=$?
[ "$rc" = 0 ] && has 'add-generic-password' && [ "$(cat "$store")" = github_pat_good ] \
  && ok "--replace asks for a new token" || bad "replace (rc=$rc)"

rm -rf "$home/venv"
run search q; rc=$?
[ "$rc" = 3 ] && grep -F 'project-history setup' "$work/out" > /dev/null && ok "not installed says to run setup" || bad "not installed (rc=$rc)"

# ticket-start N (#3112): runs brief N and inflight N, one line when both are empty
ts="${TICKET_START_TEST_SCRIPT:-$here/ticket-start}"
fakeph="$work/fake-project-history"
cat > "$fakeph" <<'SH'
#!/bin/sh
echo "ph $*" >> "$FAKE_LOG"
case "$1" in
  brief) printf '%s' "${FAKE_BRIEF:-}" ;;
  inflight) printf '%s' "${FAKE_INFLIGHT:-}" ;;
esac
SH
chmod +x "$fakeph"
tstart() { : > "$log"; env KLATCH_PROJECT_HISTORY="$fakeph" FAKE_LOG="$log" "$ts" "$@" > "$work/out" 2>&1; }
tstart 3112; rc=$?
[ "$rc" = 0 ] && has 'ph brief 3112' && has 'ph inflight 3112' && grep -F 'nothing superseding #3112' "$work/out" > /dev/null   && ok "ticket-start runs brief and inflight and says so in one line when both are empty" || bad "ticket-start empty (rc=$rc)"
FAKE_BRIEF="decision: close it" FAKE_INFLIGHT="PR 9 touches it" tstart 3112; rc=$?
[ "$rc" = 0 ] && grep -F 'decision: close it' "$work/out" > /dev/null && grep -F 'PR 9 touches it' "$work/out" > /dev/null \
  && ! grep -F 'nothing superseding' "$work/out" > /dev/null && ok "ticket-start prints what the history says and no empty line" || bad "ticket-start output (rc=$rc)"
tstart; rc=$?
[ "$rc" = 2 ] && ! has 'ph ' && ok "ticket-start without a number is refused" || bad "ticket-start no number (rc=$rc)"
tstart 12x; rc=$?
[ "$rc" = 2 ] && ! has 'ph ' && ok "ticket-start with a non-number is refused" || bad "ticket-start bad number (rc=$rc)"

[ "$fails" = 0 ] && { echo "project-history: all passed"; exit 0; }
echo "project-history: $fails failed"; exit 1
