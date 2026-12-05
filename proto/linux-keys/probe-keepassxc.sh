#!/usr/bin/env bash
# Observe KeePassXC (its Secret Service integration) through the two tools klatch calls: secret-tool and busctl (#563).
# Runs inside the keepassxc image (run.sh keepassxc). Every secret here is a throwaway made for this run.
# Prints what each call returned; it asserts nothing, the klatch tests that follow assert.
# KeePassXC has no headless mode, so it runs on a virtual display (Xvfb) and the window is driven with xdotool.
set -u
export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/tmp/xr}"
mkdir -p "$XDG_RUNTIME_DIR" && chmod 700 "$XDG_RUNTIME_DIR"
if [ -z "${KLATCH_PROBE_INNER:-}" ]; then
  KLATCH_PROBE_INNER=1 exec xvfb-run -a dbus-run-session -- bash "$0" "$@"
fi

S=org.freedesktop.secrets
B="busctl --user"
PW=throwaway-db-password
DB="$HOME/db/klatch.kdbx"
export QT_QPA_PLATFORM=xcb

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
# The click coordinates below were read off a screenshot with the main window at y=20; with no window manager the
# server puts it at 0 or 20 depending on a saved geometry, so every click is shifted by the measured difference.
WINY=20
click() { xdotool mousemove "$1" "$(($2 - 20 + WINY))" click 1; }
stop_app() {
  pkill -9 -u "$(id -u)" keepassxc 2> /dev/null
  for _ in $(seq 1 20); do
    $B list 2> /dev/null | grep -q "^$S " || break
    sleep 0.5
  done
}
start_app() {
  stop_app
  (keepassxc "$DB" > /tmp/keepassxc.log 2>&1 &)
  for _ in $(seq 1 30); do
    xdotool search --onlyvisible --name 'KeePassXC' > /dev/null 2>&1 && break
    sleep 1
  done
  sleep 3
  WINY="$(xwininfo -root -tree 2> /dev/null | grep -E '800x600\+0\+[0-9]+' | head -1 | sed -E 's/.*800x600\+0\+([0-9]+).*/\1/')"
  WINY="${WINY:-20}"
}
# type the password into the unlock screen of the main window and press Enter
unlock_in_window() {
  click 400 309
  xdotool type --delay 30 "$PW"; xdotool key Return
  sleep 4
}
# KeePassXC asks the human before it hands an entry's secret to a client ("Access Request"). Answer it with
# "Allow All & Future" (Remember ticked) and say whether a prompt was there at all.
allow_access() {
  local _
  for _ in $(seq 1 12); do
    xdotool search --onlyvisible --name 'Access Request' > /dev/null 2>&1 && break
    sleep 1
  done
  local id
  id="$(xdotool search --onlyvisible --name 'Access Request' 2> /dev/null | head -1)"
  if [ -n "$id" ]; then
    # the dialog is not placed relative to the main window: find it, and click its "Allow All & Future" button
    # (224 px right and 244 px down of its corner, read off a screenshot)
    local X Y
    eval "$(xdotool getwindowgeometry --shell "$id")"
    xdotool mousemove "$((X + 224))" "$((Y + 244))" click 1; sleep 1
    echo "  (an Access Request prompt was on screen; answered Allow All & Future)"
  else
    echo "  (no Access Request prompt appeared)"
  fi
}
# a lookup that may raise the Access Request prompt: run it in the background and answer the prompt
lookup_with_prompt() {
  local label="$1"
  rm -f /tmp/lk.rc
  (timeout 40 secret-tool lookup service klatch-probe name k1 > /tmp/lk.out 2>&1; echo "$?" > /tmp/lk.rc) &
  allow_access
  for _ in $(seq 1 30); do [ -f /tmp/lk.rc ] && break; sleep 1; done
  echo "  $label: rc=$(cat /tmp/lk.rc 2> /dev/null) out=[$(cat /tmp/lk.out)]"
}
# Database Settings, Secret Service Integration: expose the root group, then save with Ctrl+S
expose_group() {
  click 500 73; sleep 2
  for _ in 1 2 3 4 5 6; do click 59 539; done
  sleep 1
  click 59 385; sleep 1
  click 144 175; sleep 1
  click 215 205; sleep 1
  click 573 572; sleep 2
  xdotool key ctrl+s; sleep 2
}

echo "keepassxc: $(dpkg-query -W -f='${Version}' keepassxc) on $(uname -m)"

mkdir -p "$HOME/db" "$HOME/.config/keepassxc"
rm -f "$DB"
printf '%s\n%s\n' "$PW" "$PW" | keepassxc-cli db-create -p "$DB" > /dev/null 2>&1
cat > "$HOME/.config/keepassxc/keepassxc.ini" << 'EOF'
[General]
ConfigVersion=2
[FdoSecrets]
Enabled=true
[GUI]
CheckForUpdates=false
EOF

echo "== 1. the database is open in the app but locked (the Secret Service exposes nothing yet)"
start_app
state; calls
klatch_test linux_locked a_real_locked_login
klatch_test linux_locked a_locked_keyring_fails_fast

echo "== 2. unlocked in the window, the database not exposed to the Secret Service"
start_app # a fresh window: the prompts the calls above raised are gone
unlock_in_window
state
try "lookup missing" secret-tool lookup service klatch-probe name nope
try "clear missing" secret-tool clear service klatch-probe name nope
klatch_test linux_locked a_real_keyring_with_no_login
klatch_test linux_locked a_locked_keyring_fails_fast

echo "== 3. the root group exposed through Database Settings and saved"
for attempt in 1 2 3; do
  start_app
  unlock_in_window
  expose_group
  $B get-property $S /org/freedesktop/secrets org.freedesktop.Secret.Service Collections 2> /dev/null | grep -q '^ao [1-9]' && break
  echo "  (the group was not exposed on attempt $attempt, trying again)"
done
state
try "store" sh -c 'echo -n 0123456789abcdef | secret-tool store --label t service klatch-probe name k1'
lookup_with_prompt "lookup existing"
try "lookup existing again" secret-tool lookup service klatch-probe name k1
try "lookup missing" secret-tool lookup service klatch-probe name nope
try "clear missing" secret-tool clear service klatch-probe name nope
try "store replace" sh -c 'echo -n fedcba9876543210 | secret-tool store --label t service klatch-probe name k1'
try "lookup replaced" secret-tool lookup service klatch-probe name k1
try "items matching (busctl)" $B call $S /org/freedesktop/secrets org.freedesktop.Secret.Service SearchItems a{ss} 2 service klatch-probe name k1
try "clear existing" secret-tool clear service klatch-probe name k1
echo "  windows on screen after the clear: $(xdotool search --onlyvisible --name . 2> /dev/null | while read -r w; do xdotool getwindowname "$w"; done | grep -v -E '^(KeePassXC)?$' | tr '\n' '|')"
try "items matching (busctl)" $B call $S /org/freedesktop/secrets org.freedesktop.Secret.Service SearchItems a{ss} 2 service klatch-probe name k1
try "lookup after clear" secret-tool lookup service klatch-probe name k1
klatch_test linux_keyring ""
try "store again" sh -c 'echo -n 0123456789abcdef | secret-tool store --label t service klatch-probe name k1'
xdotool key ctrl+s; sleep 2

echo "== 3b. delete on its own: a fresh app with no prompt pending, store one item, clear it"
start_app
unlock_in_window
items() { try "items matching (busctl)" $B call $S /org/freedesktop/secrets org.freedesktop.Secret.Service SearchItems a{ss} 2 service klatch-probe name k2; }
try "store k2" sh -c 'echo -n 0123456789abcdef | secret-tool store --label t service klatch-probe name k2'
items
try "clear k2 (secret-tool)" secret-tool clear service klatch-probe name k2
echo "  windows on screen after the clear: $(xdotool search --onlyvisible --name . 2> /dev/null | while read -r w; do xdotool getwindowname "$w"; done | grep -v -E '^(KeePassXC)?$' | tr '\n' '|')"
items

echo "== 4. the app restarted, the database locked again, a key in it"
start_app
state; calls
klatch_test linux_locked a_real_locked_login

echo "== 5. unlocked through the app window, then read"
unlock_in_window
state
lookup_with_prompt "lookup existing"
try "lookup existing again" secret-tool lookup service klatch-probe name k1

echo "== 6. locked from the Secret Service side (Lock call)"
try "Lock" $B call $S /org/freedesktop/secrets org.freedesktop.Secret.Service Lock ao 1 /org/freedesktop/secrets/aliases/default
state; calls
