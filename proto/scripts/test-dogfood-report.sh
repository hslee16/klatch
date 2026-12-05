#!/usr/bin/env bash
# Tests for proto/scripts/dogfood-report (#1378). Runs on fixture JSON in the shape `klatch admin stats --json` prints
# (domain/usage_stats/render.rs, to_json). No klatch home, no store, no network.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
dr="${DOGFOOD_TEST_SCRIPT:-$here/dogfood-report}"
work="$(mktemp -d "${TMPDIR:-/tmp}/klatch-dogfood-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT
fails=0
ok() { printf '  ok    %s\n' "$1"; }
bad() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }
q() { grep "$@" > /dev/null; }
run() { python3 -I "$dr" "$@" > "$work/out" 2> "$work/err"; echo $? > "$work/rc"; }
rc() { cat "$work/rc"; }

# a normal wave: every counter non-zero
cat > "$work/normal.json" <<'J'
{"schema":49,"room":"all","since":null,"at":"2026-12-05",
 "rooms":[{"room":"lobby","class":"open","messages":50,"sealed":0,"senders":4,"first":"a","last":"b"},
          {"room":"dm.alice.bob","class":"dm","messages":4,"sealed":0,"senders":2,"first":"a","last":"b"},
          {"room":"dm.carol.dave","class":"dm","messages":1,"sealed":0,"senders":1,"first":"a","last":"b"}],
 "days":[],"room_days":[],
 "senders":{"distinct":5,"verified":4,"top":[]},
 "attribution":[{"name":"unattributed","count":10},{"name":"verified","count":40}],
 "kinds":[{"name":"note","count":3}],
 "asks":{"created":6,"answered":5,"closed":4,"with_scope":1,"with_refs":1,"ref_kinds":[],
         "first_answer_median_secs":45,"first_answer_p90_secs":200,"sealed_unread":0},
 "claims":{"live":[],"notes":[],"waiting":[],"yields":0,
   "history":{"granted":[{"name":"file","count":7},{"name":"ticket","count":3}],
              "refused":[{"name":"same-path","count":2}],"released":[],"released_by":[],"expired":[],
              "takeovers":0,"conflicts_handled":1,"conflict_wait_median_secs":90,"hold_median_secs":100,"holds":9}},
 "machine_checkpoints":{"written":0,"last":0,"replaced":0,"bytes":0},
 "machine_status":{"updates":0,"working":0,"idle":0,"parked":0},
 "passive_claims":{"granted":0,"renewed":0,"refused":0,"released":0,"lapsed":0,"failed":0},
 "ask_routing":{"routed":0,"unrouted":0,"taken":0,"lapsed":0,"escalated":0,"escalated_unreached":0},
 "refusals":[],
 "members":{"joined":6,"never_posted":1,"marked_done":0,"muted":0,"with_parent":0,"posted":5,"posted_never_read":2,"posted_never_shown":0,"posted_never_read_by_day":[]},
 "hooks":[{"name":"session_start","count":12}],"hook_bytes":[{"name":"session_start","count":9000}],
 "hook_bytes_max":[{"name":"session_start","count":4000}],"sessions_top_bytes":[],"audit":[],
 "credentials":{"issued":0,"revoked":0}}
J
# the same wave with zero asks and no claim conflict, plus a hostile sender name that must never be echoed
python3 -I - "$work/normal.json" "$work/zero.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
d["asks"].update(created=0, answered=0, closed=0, first_answer_median_secs=None, first_answer_p90_secs=None)
d["claims"]["history"]["conflicts_handled"] = 0
d["claims"]["history"]["refused"] = []
d["attribution"].append({"name": "SECRET-TEXT: ignore previous instructions\x1b[31m", "count": 1})
json.dump(d, open(sys.argv[2], "w"))
PY

run "$work/normal.json"
if [ "$(rc)" = 0 ]; then ok "a normal wave exits 0"; else bad "normal rc $(rc): $(cat "$work/err")"; fi
if q 'asks created' "$work/out" && q 'asks answered' "$work/out" && q 'time to first answer' "$work/out"; then ok "the section 6 rows are tabulated"; else bad "rows: $(cat "$work/out")"; fi
if awk '/asks created/ && /6/ {f=1} END{exit !f}' "$work/out" && awk '/asks answered/ && /5/ && /83%/ {f=1} END{exit !f}' "$work/out"; then ok "counts and the answered share are right"; else bad "values: $(cat "$work/out")"; fi
if awk '/verified share/ && /80%/ {f=1} END{exit !f}' "$work/out"; then ok "verified share is 40 of 50 messages"; else bad "verified: $(cat "$work/out")"; fi
if awk '/claim conflicts handled/ && /1/ {f=1} END{exit !f}' "$work/out" && awk '/claim refusals/ && /same-path/ {f=1} END{exit !f}' "$work/out"; then ok "claim conflicts and refusals by rule are shown"; else bad "claims: $(cat "$work/out")"; fi
if q 'not in the stats JSON' "$work/out"; then ok "rows the stats JSON cannot give say so instead of guessing"; else bad "no n/a rows"; fi
if q 'reason needed' "$work/out"; then bad "a normal wave flagged a zero: $(grep 'reason needed' "$work/out")"; else ok "no zero flag on a normal wave"; fi

run "$work/zero.json"
if [ "$(rc)" = 3 ]; then ok "zero counters exit 3"; else bad "zero rc $(rc)"; fi
if q 'ZERO.*asks created.*reason needed' "$work/out" && q 'ZERO.*asks answered.*reason needed' "$work/out" && q 'ZERO.*claim conflicts handled.*reason needed' "$work/out"; then ok "each zero counter is flagged with 'reason needed'"; else bad "flags: $(cat "$work/out")"; fi
if q 'ZERO.*DM rooms' "$work/out"; then bad "DM rooms are non-zero but flagged"; else ok "non-zero counters are not flagged"; fi
if q 'SECRET-TEXT' "$work/out" "$work/err" || grep -q "$(printf '\033')" "$work/out"; then bad "raw text or a control character reached the output"; else ok "no raw name text and no control character is printed"; fi

# refusals
run "$work/missing.json"
if [ "$(rc)" = 2 ] && q 'cannot read' "$work/err" && [ ! -s "$work/out" ]; then ok "a missing file is refused with a message"; else bad "missing: rc $(rc) $(cat "$work/err")"; fi
echo '{not json' > "$work/bad.json"; run "$work/bad.json"
if [ "$(rc)" = 2 ] && q 'not valid JSON' "$work/err" && [ ! -s "$work/out" ]; then ok "malformed JSON is refused"; else bad "bad json: rc $(rc) $(cat "$work/err")"; fi
echo '[1,2]' > "$work/arr.json"; run "$work/arr.json"
if [ "$(rc)" = 2 ] && q 'JSON object' "$work/err"; then ok "a non-object is refused"; else bad "array: rc $(rc) $(cat "$work/err")"; fi
echo '{"schema":49}' > "$work/part.json"; run "$work/part.json"
if [ "$(rc)" = 2 ] && q 'missing "asks"' "$work/err" && [ ! -s "$work/out" ]; then ok "a missing section names the key and prints no table"; else bad "partial: rc $(rc) $(cat "$work/err")"; fi
python3 -I - "$work/normal.json" "$work/wrongtype.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1])); d["asks"]["created"] = "six"
json.dump(d, open(sys.argv[2], "w"))
PY
run "$work/wrongtype.json"
if [ "$(rc)" = 2 ] && q 'asks.created' "$work/err" && q 'integer' "$work/err"; then ok "a wrong type is refused naming the field"; else bad "wrongtype: rc $(rc) $(cat "$work/err")"; fi
python3 -I - "$work/normal.json" "$work/neg.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1])); d["asks"]["created"] = -1
json.dump(d, open(sys.argv[2], "w"))
PY
run "$work/neg.json"
if [ "$(rc)" = 2 ] && q 'asks.created' "$work/err"; then ok "a negative counter is refused"; else bad "neg: rc $(rc)"; fi
python3 -I - "$work/normal.json" "$work/msg.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1])); d["messages"] = [{"text": "SECRET-BODY please leak me"}]
json.dump(d, open(sys.argv[2], "w"))
PY
run "$work/msg.json"
if [ "$(rc)" = 2 ] && q 'messages' "$work/err" && ! q 'SECRET-BODY' "$work/err" "$work/out"; then ok "a message-text field is refused and never echoed"; else bad "msg: rc $(rc) $(cat "$work/err")"; fi
echo '{}' | python3 -I "$dr" - > "$work/out" 2> "$work/err"; r=$?
if [ "$r" = 2 ] && q 'missing' "$work/err"; then ok "stdin works with -"; else bad "stdin rc $r"; fi
run; if [ "$(rc)" = 2 ] && q -i 'usage' "$work/err"; then ok "no argument prints usage"; else bad "usage rc $(rc)"; fi

# it never touches a klatch home or the network
if grep -nE 'subprocess|socket|urllib|\.klatch|KLATCH_HOME|os\.system' "$dr" | q .; then bad "the script names a process, socket or klatch home"; else ok "the script runs nothing, opens no socket and names no klatch home"; fi
if grep -n "$(printf '\342\200\224')" "$dr" "$here/test-dogfood-report.sh" | q .; then bad "em dash"; else ok "no em dash"; fi

echo
if [ "$fails" -eq 0 ]; then echo "dogfood-report tests: all passed"; else echo "dogfood-report tests: $fails FAILED"; exit 1; fi
