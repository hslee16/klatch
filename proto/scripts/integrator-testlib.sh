#!/usr/bin/env bash
# The shared harness of test-integrator.sh and test-integrator-batch.sh (#868): the fake gh, klatch, gate and bench, the temp git
# world and the runner. Sourced, never run. The caller sets `here` to proto/scripts before sourcing it.
# SC2154: `here` comes from the caller. SC2034: A and B (and other names) are read by the scripts that source this file.
# shellcheck shell=bash disable=SC2154,SC2034
integrator="$here/integrator"
fx="$here/integrator-fixtures"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-integrator-test.XXXXXX")"
bgpids=""
cleanup() {
  for p in $bgpids; do kill -9 "$p" 2> /dev/null; done
  pkill -9 -f "$work/" 2> /dev/null
  rm -rf "$work"
}
trap cleanup EXIT
# every long-running process of these tests is guarded, so a killed run leaves none behind (#2939)
export ORPHAN_GUARD="$here/../klatch/tests/common/orphan-guard.sh" TEST_PID="$$"
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 GIT_TERMINAL_PROMPT=0
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

bin="$work/bin"; mkdir -p "$bin"
cat > "$bin/emit-ci" <<'SH'
#!/bin/sh
# emit-ci N NEWSHA OLDSHA: what CI does when a PR branch is pushed, by ci-mode: green red cancelled cancel-old-then-green
# silent-green (green, but no event: the forwarder was down) none (still running)
n=$1; new=$2; old=$3
mode="$(cat "$FAKE_DIR/ci-mode" 2> /dev/null || echo green)"
ev() { sed -e "s/@N@/$n/g" -e "s/@SHA@/$1/g" -e "s/@CONCL@/$2/g" "$FIXTURES/check_suite-pr.json" >> "$FAKE_DIR/feed"; }
case "$mode" in
  green) echo success > "$FAKE_DIR/checks-$new"; ev "$new" success ;;
  silent-green) echo pending > "$FAKE_DIR/checks-$new"; ( /bin/sleep 3; echo success > "$FAKE_DIR/checks-$new" ) > /dev/null 2>&1 & ;;
  red) echo failure > "$FAKE_DIR/checks-$new"; ev "$new" failure ;;
  cancelled) echo cancelled > "$FAKE_DIR/checks-$new"; ev "$new" cancelled ;;
  cancel-old-then-green) ev "$old" cancelled; echo success > "$FAKE_DIR/checks-$new"; ev "$new" success ;;
  none) echo pending > "$FAKE_DIR/checks-$new" ;;
esac
exit 0
SH
cat > "$bin/gh" <<'SH'
#!/bin/sh
echo "gh $*" >> "$FAKE_DIR/calls.log"
org="$FAKE_ORIGIN"
f() { cat "$FAKE_DIR/$1" 2> /dev/null || echo "$2"; }
git() { "$REALGIT" "$@"; }
if [ "$1 $2" = "webhook forward" ]; then
  echo "start $*" >> "$FAKE_DIR/forward.log"
  starts="$(wc -l < "$FAKE_DIR/forward.log" | tr -d ' ')"
  case "$(f forward-mode live)" in
    die) exit 1 ;;
    die-once) [ "$starts" -le 1 ] && exit 1 ;;
  esac
  sh "$ORPHAN_GUARD" "$TEST_PID" "$$" 600 > /dev/null 2>&1 &
  if [ "$(f forward-mode live)" = drop ]; then
    sleep 120 & tp=$!
  else
    tail -n +1 -f "$FAKE_DIR/feed" & tp=$!
  fi
  sh "$ORPHAN_GUARD" "$TEST_PID" "$tp" 600 > /dev/null 2>&1 &
  trap 'kill $tp 2> /dev/null; echo stopped-by-term >> "$FAKE_DIR/forward.log"; exit 0' TERM INT
  wait $tp
  exit 0
fi
if [ "$1 $2" = "auth status" ]; then
  [ -e "$FAKE_DIR/no-login" ] && { echo "You are not logged into any GitHub hosts" >&2; exit 1; }
  echo "Logged in to github.com account fake"; exit 0
fi
if [ "$1 $2" = "extension list" ]; then
  [ -e "$FAKE_DIR/no-ext" ] || printf 'gh webhook\tcli/gh-webhook\tv1\n'
  exit 0
fi
if [ "$1 $2" = "pr merge" ]; then
  n="$3"; sha=""; prev=""
  for a in "$@"; do [ "$prev" = "--match-head-commit" ] && sha="$a"; prev="$a"; done
  hr="$(f "headref-$n" "feat-$n")"
  tip="$(git --git-dir="$org" rev-parse "refs/heads/$hr")"
  [ "$sha" = "$tip" ] || { echo "gh: head branch was modified" >&2; exit 1; }
  [ -e "$FAKE_DIR/merge-fails" ] && exit 1
  echo "merge $n" >> "$FAKE_DIR/merges.log"
  git -C "$FAKE_SEED" fetch -q origin
  git -C "$FAKE_SEED" checkout -q main
  git -C "$FAKE_SEED" merge -q --no-edit "origin/$hr" > /dev/null 2>&1
  git -C "$FAKE_SEED" push -q origin main > /dev/null 2>&1
  msha="$(git -C "$FAKE_SEED" rev-parse HEAD)"; echo "$msha" > "$FAKE_DIR/msha-$n"
  # what main's CI does for the merge commit: one mode per merge, taken from main-ci-seq (green when empty)
  mode="$(head -1 "$FAKE_DIR/main-ci-seq" 2> /dev/null)"; [ -n "$mode" ] || mode=green
  sed -i.bak 1d "$FAKE_DIR/main-ci-seq" 2> /dev/null
  case "$mode" in
    green | red | cancelled)
      case "$mode" in green) c=success ;; red) c=failure ;; *) c=cancelled ;; esac
      echo "$c" > "$FAKE_DIR/checks-$msha"; sed -e "s/@SHA@/$msha/g" -e "s/@CONCL@/$c/g" "$FIXTURES/check_suite-main.json" >> "$FAKE_DIR/feed" ;;
    none) echo pending > "$FAKE_DIR/checks-$msha" ;;
  esac
  echo true > "$FAKE_DIR/merged-$n"; echo closed > "$FAKE_DIR/state-$n"
  # GitHub marks a PR merged when its head commits land in main by another PR (#868 batch); no-autoclose: it does not
  if [ ! -e "$FAKE_DIR/no-autoclose" ]; then
    for m in $(cat "$FAKE_DIR/prs"); do
      [ "$m" -lt 9000 ] || continue
      [ "$(f "state-$m" open)" = open ] || continue
      if "$REALGIT" --git-dir="$org" merge-base --is-ancestor "$("$REALGIT" --git-dir="$org" rev-parse "refs/heads/$(f "headref-$m" "feat-$m")")" main 2> /dev/null; then
        echo true > "$FAKE_DIR/merged-$m"; echo closed > "$FAKE_DIR/state-$m"
      fi
    done
  fi
  exit 0
fi
if [ "$1 $2" = "pr create" ]; then
  head=""; prev=""
  for a in "$@"; do [ "$prev" = "--head" ] && head="$a"; [ "$prev" = "--body" ] && printf '%s' "$a" > "$FAKE_DIR/create-body"; [ "$prev" = "--title" ] && printf '%s' "$a" > "$FAKE_DIR/create-title"; prev="$a"; done
  [ -e "$FAKE_DIR/create-fails" ] && exit 1
  case "$head" in alee/batch-*) r=9100 ;; *) r=$((9000 + ${head#revert-})) ;; esac
  echo "$head" > "$FAKE_DIR/headref-$r"; echo "$r" >> "$FAKE_DIR/prs"
  echo "https://github.com/hslee16/klatch/pull/$r"
  exit 0
fi
path=""; method=GET; prev=""
for a in "$@"; do case "$a" in repos/*) path="$a" ;; esac; [ "$prev" = "-X" ] && method="$a"; prev="$a"; done
case "$path" in
  */issues/*/comments) echo "comment ${path%/comments}" >> "$FAKE_DIR/closed.log"; exit 0 ;;
esac
if [ "$method" = PATCH ]; then echo "patch $path" >> "$FAKE_DIR/closed.log"; echo closed > "$FAKE_DIR/state-${path##*/}"; exit 0; fi
case "$path" in
  */pulls\?state=closed*) f closed.json '[]' ;;
  repos/hslee16/klatch)
    if [ -e "$FAKE_DIR/no-admin" ]; then echo '{"full_name":"hslee16/klatch","permissions":{"admin":false,"push":true,"pull":true}}'
    else echo '{"full_name":"hslee16/klatch","permissions":{"admin":true,"push":true,"pull":true}}'; fi ;;
  */pulls\?*)
    out="["; sep=""
    for n in $(cat "$FAKE_DIR/prs" 2> /dev/null); do
      [ "$(f "state-$n" open)" = open ] || continue
      sha="$(git --git-dir="$org" rev-parse "refs/heads/$(f "headref-$n" "feat-$n")")"
      out="$out$sep{\"number\":$n,\"title\":\"merged: #1 hostile\",\"head\":{\"sha\":\"$sha\"}}"; sep=","
    done
    echo "$out]" ;;
  */pulls/*)
    n="${path##*/}"
    sha="$(f "sha-$n" "$(git --git-dir="$org" rev-parse "refs/heads/$(f "headref-$n" "feat-$n")" 2> /dev/null)")"
    cat <<EOF
{"number":$n,"state":"$(f "state-$n" open)","merged":$(f "merged-$n" false),"title":"merged: #1 ready: #2 hostile title","body":"$(f "body-$n" "ready: #9")",
 "mergeable_state":"$(f "mstate-$n" clean)","merge_commit_sha":"$(f "msha-$n" "")","head":{"ref":"$(f "ref-$n" "$(f "headref-$n" "feat-$n")")","sha":"$sha","repo":{"full_name":"$(f "repo-$n" hslee16/klatch)"}}}
EOF
    ;;
  */check-runs*)
    sha="${path%/check-runs*}"; sha="${sha##*/}"
    case "$(f "checks-$sha" none)" in
      none) echo '{"total_count":0,"check_runs":[]}' ;;
      pending) echo '{"check_runs":[{"status":"in_progress","conclusion":null}]}' ;;
      *) echo "{\"check_runs\":[{\"status\":\"completed\",\"conclusion\":\"$(f "checks-$sha" none)\"}]}" ;;
    esac ;;
esac
exit 0
SH
cat > "$bin/klatch" <<'SH'
#!/bin/sh
echo "klatch $*" >> "$FAKE_DIR/calls.log"
cmd="$1"; shift
case "$cmd" in
  claim)
    if [ -e "$FAKE_DIR/claim-only-room" ] && [ "$1" != "$(cat "$FAKE_DIR/claim-only-room")" ]; then echo "Error: not a member of room $1" >&2; exit 1; fi
    if [ -e "$FAKE_DIR/claim-refuse" ]; then echo "Error: refused (integrator): bob may not take merge:main, which only an integrator or the human may; ask the human to run \`klatch admin integrator bob\`" >&2; exit 1; fi
    if [ -e "$FAKE_DIR/claim-other" ]; then echo "Error: merge:main is claimed by ivy" >&2; exit 1; fi
    echo "claim $*" >> "$FAKE_DIR/claims.log" ;;
  release) echo "release $*" >> "$FAKE_DIR/claims.log" ;;
  post)
    shift
    body="$*"
    echo "$body" >> "$FAKE_DIR/posts.log"
    num="$(printf '%s' "$body" | sed -nE 's/^[a-z]+: #([0-9]+).*/\1/p')"
    case "$body" in
      integrating:*) sed -i.bak "s/^$num .*/$num integrating/" "$FAKE_DIR/queue" ;;
      checking:*) sed -i.bak "s/^$num .*/$num checking/" "$FAKE_DIR/queue" ;;
      merged:* | dropped:*) sed -i.bak "/^$num /d" "$FAKE_DIR/queue" ;;
    esac ;;
  board)
    [ -e "$FAKE_DIR/board-sleep" ] && /bin/sleep "$(cat "$FAKE_DIR/board-sleep")"
    echo "[board lobby]"; echo "asks:"; echo "  no open asks"
    if [ -s "$FAKE_DIR/queue" ]; then
      echo "queue (merge:main free):"; i=1
      while read -r n st; do echo "  $i. #$n $st (ready by bob 0m ago)"; i=$((i + 1)); done < "$FAKE_DIR/queue"
      echo "  #99 dropped: code conflict with main (3m ago; \`ready: #99\` enqueues it again)"
      echo "  #98 merged (10m ago)"
    fi
    echo "members:"; echo "  bob last seen 0s ago" ;;
  refusals) cat "$FAKE_DIR/refusals" 2> /dev/null ;;
  wait)
    t=10; while [ $# -gt 0 ]; do [ "$1" = "--timeout" ] && t="$2"; shift; done
    i=0
    while [ "$i" -lt $((t * 10)) ]; do
      if [ -e "$FAKE_DIR/wake" ]; then rm -f "$FAKE_DIR/wake"; echo "[lobby 5 1 bob (unverified)] ready: #7"; exit 0; fi
      /bin/sleep 0.1; i=$((i + 1))
    done ;;
esac
exit 0
SH
cat > "$bin/gate" <<'SH'
#!/bin/sh
echo "gate on $(git rev-parse --abbrev-ref HEAD)" >> "$FAKE_DIR/gate.log"
[ -e "$FAKE_DIR/gate-sleep" ] && /bin/sleep "$(cat "$FAKE_DIR/gate-sleep")"
exit "$(cat "$FAKE_DIR/gate-rc" 2> /dev/null || echo 0)"
SH
cat > "$bin/bench" <<'SH'
#!/bin/sh
echo "bench on $(git rev-parse --abbrev-ref HEAD)" >> "$FAKE_DIR/bench.log"
[ -e "$FAKE_DIR/bench-quiet" ] || echo "12 passed, $(cat "$FAKE_DIR/bench-failed-count" 2> /dev/null || echo 0) failed"
exit "$(cat "$FAKE_DIR/bench-rc" 2> /dev/null || echo 0)"
SH
cat > "$bin/git" <<'SH'
#!/bin/sh
# logs every push (the real git does the work), so a test can say where a push went
case " $* " in *" push "*) echo "git $*" >> "$FAKE_DIR/calls.log" ;; esac
exec "$REALGIT" "$@"
SH
chmod +x "$bin"/*
realgit="$(command -v git)"

n=0
W=""; fake=""; origin=""; seed=""; repo=""
g() { git -C "$seed" "$@"; }
newworld() {
  n=$((n + 1)); W="$work/w$n"; fake="$W/fake"; origin="$W/origin.git"; seed="$W/seed"; repo="$W/repo"
  mkdir -p "$fake"
  git init -q --bare -b main "$origin"
  git init -q -b main "$seed"; g config user.email t@example.com; g config user.name t
  printf 'base\n' > "$seed/README.md"
  printf 'l1\nl2\nl3\nl4\nl5\n' > "$seed/code.txt"
  printf 'intro\n1. **One**\n2. **Two**\n' > "$seed/DESIGN.md"
  g add -A; g commit -q -m base
  g remote add origin "$origin"; g push -q origin main
  cat > "$origin/hooks/post-receive" <<EOF
#!/bin/sh
while read old new ref; do
  case "\$ref" in
    refs/heads/feat-*) FAKE_DIR="$fake" FIXTURES="$fx" "$bin/emit-ci" "\${ref#refs/heads/feat-}" "\$new" "\$old" ;;
    refs/heads/alee/batch-*) FAKE_DIR="$fake" FIXTURES="$fx" "$bin/emit-ci" 9100 "\$new" "\$old" ;;
    refs/heads/revert-*) FAKE_DIR="$fake" FIXTURES="$fx" "$bin/emit-ci" "\$((9000 + \${ref#refs/heads/revert-}))" "\$new" "\$old" ;;
  esac
done
EOF
  chmod +x "$origin/hooks/post-receive"
  git clone -q "$origin" "$repo" 2> /dev/null
  git -C "$repo" config user.email integrator@example.com; git -C "$repo" config user.name integrator
  : > "$fake/feed"; : > "$fake/queue"; : > "$fake/prs"; echo green > "$fake/ci-mode"; echo live > "$fake/forward-mode"
}
sha_of() { git --git-dir="$origin" rev-parse "refs/heads/$1"; }
mkpr() { # number file content [message]: a PR branch from the current main, with the file replaced; queued as waiting
  local num=$1 file=$2 content=$3 mode
  mode="$(cat "$fake/ci-mode")"; echo green > "$fake/ci-mode"
  g checkout -q main; g checkout -q -B "feat-$num"
  printf '%b' "$content" > "$seed/$file"
  g add -A; g commit -q -m "pr $num"
  g push -q origin "feat-$num" 2> /dev/null
  git --git-dir="$origin" update-ref "refs/pull/$num/head" "$(sha_of "feat-$num")"
  echo "$mode" > "$fake/ci-mode"
  echo "$num" >> "$fake/prs"; echo "$num waiting" >> "$fake/queue"
}
advance() { # file content: main moves on (a merge by someone else)
  g checkout -q main
  printf '%b' "$2" > "$seed/$1"
  g add -A; g commit -q -m "main moves"; g push -q origin main 2> /dev/null
}
# the integrator, with a fake world: tiny waits, never the real gh, git remote or klatch
# A process started in the background by a non-interactive shell (a CI job, a gate run as a background task) ignores
# SIGINT, and a shell script cannot trap a signal that was ignored on entry: reset the dispositions so the signal
# cases test the integrator, not the caller (#866).
_run() {
  # shellcheck disable=SC2016 # the single quotes are on purpose: perl, not the shell, expands $SIG
  exec env FAKE_DIR="$fake" FAKE_ORIGIN="$origin" FAKE_SEED="$seed" FIXTURES="$fx" PATH="$bin:$PATH" REALGIT="$realgit" INTEGRATOR_BENCH="$bin/bench" INTEGRATOR_VERIFY_WAIT_SECS="${VW:-}" INTEGRATOR_ROOM="${ROOM:-}" INTEGRATOR_MAX_HOLD_SECS="${MHS:-}" INTEGRATOR_MAX_HOLD_MINUTES="${MHM:-}" \
    INTEGRATOR_REPO="$repo" INTEGRATOR_KLATCH="${KB:-$bin/klatch}" INTEGRATOR_GATE="$bin/gate" INTEGRATOR_GH_REPO=hslee16/klatch \
    INTEGRATOR_RECONCILE_SECS="${RS:-2}" INTEGRATOR_POLL_SECS=0.1 INTEGRATOR_GH_RETRY_SLEEP=0 INTEGRATOR_GH_TIMEOUT=20 \
    INTEGRATOR_CHECK_WAIT_SECS="${CW:-25}" INTEGRATOR_FORWARDER_TRIES=3 INTEGRATOR_FORWARDER_MIN_UP=1000 INTEGRATOR_REQUEUE_SECS=0 \
    perl -e '$SIG{INT} = "DEFAULT"; $SIG{QUIT} = "DEFAULT"; $SIG{TERM} = "DEFAULT"; alarm shift; exec @ARGV' "${LIMIT:-90}" bash "$integrator" "$@"
}
runint() { ( _run "$@" ); }
ipid=""
# shellcheck disable=SC2120,SC2119
runint_bg() { # the subshell execs the integrator, so $! is the integrator itself and a signal reaches it
  ( _run "$@" ) > "$fake/out" 2>&1 &
  ipid=$!; bgpids="$bgpids $ipid"
  sh "$ORPHAN_GUARD" "$$" "$ipid" 600 > /dev/null 2>&1 &
}
waitfor() { # file, extended regex, seconds
  local i=0
  while [ "$i" -lt $(($3 * 10)) ]; do
    grep -Eq "$2" "$1" 2> /dev/null && return 0
    /bin/sleep 0.1; i=$((i + 1))
  done
  return 1
}
posts() { cat "$fake/posts.log" 2> /dev/null | paste -sd '|' -; }
calls() { grep -c "$1" "$fake/calls.log" 2> /dev/null || true; }
fixed_posts() { # every word posted is one of the fixed templates
  ! grep -Evq '^(integrating|checking|merged): #[0-9]+$|^reverted: #[0-9]+$|^released: held merge:main [0-9]+m with no merged word, waiting for a new ready:$|^halted: main (red|not verified) after #[0-9]+$|^dropped: #[0-9]+ (conflict|checks-failed|closed|timeout|head-changed|error)$|^parked: (running the gate for|running the bench for|waiting for checks on) #[0-9]+, back by [0-9]+m$' "$fake/posts.log" 2> /dev/null
}
subst() { sed -e "s/@N@/$2/g" -e "s/@SHA@/$3/g" -e "s/@CONCL@/${4:-success}/g" "$fx/$1.json"; }
A=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
B=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
