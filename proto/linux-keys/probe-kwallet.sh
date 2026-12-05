#!/usr/bin/env bash
# Observe KWallet (ksecretd, the Secret Service provider) through the two tools klatch calls: secret-tool and busctl
# (#563). Runs inside the kwallet image (run.sh kwallet). Every secret here is a throwaway made for this run.
# Prints what each call returned; it asserts nothing, the klatch tests that follow assert.
set -u
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/tmp/xr}"
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
if [ -z "${KLATCH_PROBE_INNER:-}" ]; then
  # a virtual display for the daemon's prompts, and a private session bus
  KLATCH_PROBE_INNER=1 exec xvfb-run -a dbus-run-session -- bash "$0" "$@"
fi

S=org.freedesktop.secrets
B="busctl --user"
PW=throwaway-wallet-password

# run a command with a 10 s limit (klatch's own limit) and print its exit code, time and output
try() {
  local label="$1"; shift
  local s e out rc
  s="${EPOCHREALTIME/./}"
  out="$(timeout 10 "$@" 2>&1)"; rc=$?
  e="${EPOCHREALTIME/./}"
  printf '  %-34s rc=%-3s %5s ms  out=[%s]\n' "$label" "$rc" "$(((e - s) / 1000))" "$(echo "$out" | head -3 | tr '\n' '|')"
}
# run an ignored klatch test (built by run.sh into the shared target volume) against the provider in its present state
klatch_test() {
  local file="$1" filter="$2" bin out
  # cargo puts a test binary under debug/deps, or under debug/build/<package>/<hash>/out with its newer layout
  bin="$(find "$CARGO_TARGET_DIR/debug" -type f -perm -u+x -name "$file-*" ! -name '*.d' 2> /dev/null | head -1)"
  [ -n "$bin" ] || { echo "  klatch test $file: no test binary (run.sh builds it)"; return; }
  out="$(timeout 120 "$bin" --ignored --test-threads=1 "$filter" 2>&1)"
  echo "  klatch test [$file $filter]: $(echo "$out" | grep -E '^test result' | head -1)"
  echo "$out" | grep -E 'reported as|no reason given|panicked at|^test .* FAILED|error' | head -6 | sed 's/^/    /'
}
state() {
  echo " state:"
  try "Locked (default alias)" $B get-property $S /org/freedesktop/secrets/aliases/default org.freedesktop.Secret.Collection Locked
  try "ReadAlias default" $B call $S /org/freedesktop/secrets org.freedesktop.Secret.Service ReadAlias s default
  try "Collections" $B get-property $S /org/freedesktop/secrets org.freedesktop.Secret.Service Collections
}
calls() {
  echo " secret-tool:"
  try "lookup existing" secret-tool lookup service klatch-probe name k1
  try "lookup missing" secret-tool lookup service klatch-probe name nope
  try "clear missing" secret-tool clear service klatch-probe name nope
  try "clear existing" secret-tool clear service klatch-probe name k1
}
start_daemon() {
  # Stop the old daemon cleanly first: a SIGKILL right after a store loses the secret (the item survives with an
  # empty secret, measured), because the wallet is written on lock or exit. Then it must be gone from the bus before
  # the next one starts, or it keeps answering.
  $B call $S /org/freedesktop/secrets org.freedesktop.Secret.Service Lock ao 1 /org/freedesktop/secrets/aliases/default \
    > /dev/null 2>&1
  sleep 1
  pkill -TERM -u "$(id -u)" ksecretd 2> /dev/null
  for _ in $(seq 1 20); do
    $B list 2> /dev/null | grep -q "^$S " || break
    sleep 0.5
  done
  pkill -9 -u "$(id -u)" ksecretd 2> /dev/null
  (env "$@" ksecretd > /tmp/ksecretd.log 2>&1 &)
  sleep 4
}
# wait until the daemon has put a prompt window on the display
wait_prompt() {
  local _
  for _ in $(seq 1 30); do
    xdotool search --onlyvisible --name 'KDE Wallet Service' > /dev/null 2>&1 && break
    sleep 1
  done
  sleep 2
}
# drive the first-run wizard on the virtual display: blowfish, finish, the password twice
drive_wizard() {
  wait_prompt
  xdotool mousemove 420 434 click 1; sleep 0.5
  xdotool mousemove 742 629 click 1; sleep 2
  xdotool mousemove 660 474 click 1
  xdotool type --delay 30 "$PW"; xdotool key Tab; xdotool type --delay 30 "$PW"; sleep 1
  xdotool key Return
}
# drive the unlock prompt (a single password field)
drive_unlock() {
  wait_prompt
  xdotool mousemove 660 474 click 1; xdotool type --delay 30 "$PW"; xdotool key Return
}

echo "ksecretd: $(dpkg-query -W -f='${Version}' kwallet6) on $(uname -m)"

echo "== 1. no wallet exists yet (headless daemon, no display for prompts)"
start_daemon QT_QPA_PLATFORM=offscreen
state; calls
klatch_test linux_locked a_real_keyring_with_no_login
klatch_test linux_locked a_locked_keyring_fails_fast
try "store (needs the wizard)" sh -c 'echo -n 0123456789abcdef | secret-tool store --label t service klatch-probe name k1'

echo "== 2. the wallet is created through the wizard (graphical, driven with xdotool) and holds one item"
start_daemon
rm -f /tmp/store.rc
(echo -n 0123456789abcdef | timeout 60 secret-tool store --label t service klatch-probe name k1; echo "$?" > /tmp/store.rc) &
drive_wizard
for _ in $(seq 1 30); do [ -f /tmp/store.rc ] && break; sleep 1; done
echo "  store through the wizard: rc=$(cat /tmp/store.rc 2> /dev/null || echo unfinished)"
state

echo "== 3. the wallet exists and the daemon has restarted (locked; prompts go nowhere, offscreen)"
start_daemon QT_QPA_PLATFORM=offscreen
state; calls
klatch_test linux_locked a_real_locked_login
klatch_test linux_locked a_locked_keyring_fails_fast

echo "== 4. unlocked through the prompt, then read, replace, delete"
start_daemon
rm -f /tmp/lookup.rc
(timeout 40 secret-tool lookup service klatch-probe name k1 > /tmp/lookup.out 2>&1; echo "$?" > /tmp/lookup.rc) &
drive_unlock
for _ in $(seq 1 30); do [ -f /tmp/lookup.rc ] && break; sleep 1; done
echo "  lookup that raised the prompt: rc=$(cat /tmp/lookup.rc 2> /dev/null) out=[$(cat /tmp/lookup.out)]"
state
try "store replace" sh -c 'echo -n fedcba9876543210 | secret-tool store --label t service klatch-probe name k1'
try "lookup replaced" secret-tool lookup service klatch-probe name k1
try "clear existing" secret-tool clear service klatch-probe name k1
try "lookup after clear" secret-tool lookup service klatch-probe name k1
klatch_test linux_keyring ""

echo "== 5. locked again by the Lock call (a session that ended)"
try "Lock" $B call $S /org/freedesktop/secrets org.freedesktop.Secret.Service Lock ao 1 /org/freedesktop/secrets/aliases/default
state; calls
klatch_test linux_locked a_real_locked_login

echo "== 6. the daemon is killed with SIGKILL right after the wallet was created and a key stored"
pkill -TERM -u "$(id -u)" ksecretd 2> /dev/null; sleep 2
rm -rf "$HOME/.local/share/kwalletd" "$HOME/.config/kwalletrc"
start_daemon
rm -f /tmp/store.rc
(echo -n 0123456789abcdef | timeout 60 secret-tool store --label t service klatch-probe name k1; echo "$?" > /tmp/store.rc) &
drive_wizard
for _ in $(seq 1 30); do [ -f /tmp/store.rc ] && break; sleep 1; done
try "lookup before the kill" secret-tool lookup service klatch-probe name k1
pkill -9 -u "$(id -u)" ksecretd
start_daemon
rm -f /tmp/lookup.rc
(timeout 40 secret-tool lookup service klatch-probe name k1 > /tmp/lookup.out 2>&1; echo "$?" > /tmp/lookup.rc) &
drive_unlock
for _ in $(seq 1 30); do [ -f /tmp/lookup.rc ] && break; sleep 1; done
echo "  lookup after restart and unlock: rc=$(cat /tmp/lookup.rc 2> /dev/null) out=[$(cat /tmp/lookup.out)] (empty output with rc 0 is an item with an empty secret)"
