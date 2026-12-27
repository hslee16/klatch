#!/usr/bin/env bash
# Runs inside the throwaway container of release/linux-install-rehearsal.sh (#1253), never on a real machine: it installs
# packages, adds a user and removes that user's klatch data. Arguments: method, semver, PyPI version, tag.
# shellcheck disable=SC1091,SC2015 # ok only echoes, so A && ok || bad never runs both
set -uo pipefail
method="$1" version="$2" pypi="$3" tag="$4"
[ -f /.dockerenv ] || { echo "rehearsal: not in a container; refusing" >&2; exit 2; }

if [ "$(id -u)" -eq 0 ]; then
  export DEBIAN_FRONTEND=noninteractive
  { apt-get update -qq && apt-get install -y -qq curl python3 util-linux > /dev/null; } || exit 1
  if [ "$method" = pipx ]; then apt-get install -y -qq pipx > /dev/null || pip install -q pipx || exit 1; fi
  useradd -m rehearse || exit 1
  # a clean login environment; the toolchain of the rust image stays reachable for the cargo method
  keep="PATH=$PATH"
  [ -z "${RUSTUP_HOME:-}" ] || keep="$keep RUSTUP_HOME=$RUSTUP_HOME"
  # shellcheck disable=SC2086
  exec su - rehearse -c "env $keep bash /tmp/rehearsal.sh $method $version $pypi $tag"
fi

fails=0
ok() { echo "  ok    $1"; }
bad() { echo "  FAIL  $1"; [ -z "${2:-}" ] || printf '%s\n' "$2" | sed 's/^/        /' | tail -15; fails=1; }
# step NAME COMMAND...: the command must succeed; its output is shown when it does not
step() { local what="$1" out; shift; if out="$("$@" 2>&1)"; then ok "$what"; else bad "$what" "$out"; fi; }

export PATH="$HOME/.local/bin:$HOME/.cargo/bin:$PATH"
cd "$HOME" || exit 1
echo "  -- $(. /etc/os-release && echo "$PRETTY_NAME"), $(uname -m), method $method"

case "$method" in
  pipx) step "pipx install klatch==$pypi" pipx install "klatch==$pypi" ;;
  installer)
    step "download install.sh" curl --proto '=https' --tlsv1.2 -fsSLO https://raw.githubusercontent.com/hslee16/klatch/main/install/install.sh
    step "sh install.sh" env "KLATCH_VERSION=$tag" sh install.sh ;;
  cargo) step "cargo install klatch --version $version" cargo install klatch --version "$version" --locked --root "$HOME/.local" ;;
esac
command -v klatch > /dev/null || { bad "klatch is on PATH"; exit 1; }
got="$(klatch --version 2>&1)"
case "$got" in "klatch $version ("*) ok "klatch --version: $got" ;; *) bad "klatch --version" "$got" ;; esac
if [ "$method" != cargo ]; then
  got="$(klatch-server --version 2>&1)"
  [ "$got" = "klatch-server $version" ] && ok "klatch-server --version" || bad "klatch-server --version" "$got"
fi

mkdir -p project && cd project || exit 1
step "klatch init --scope both" klatch init --scope both --yes
[ -s .claude/settings.local.json ] && [ -s "$HOME/.claude/settings.json" ] && ok "both settings files written" || bad "settings files are missing"

step "quickstart: alice joins" env KLATCH_NAME=alice klatch join lobby
step "quickstart: alice posts" env KLATCH_NAME=alice klatch post lobby "starting on the parser"
step "quickstart: bob joins" env KLATCH_NAME=bob klatch join lobby
got="$(KLATCH_NAME=bob klatch read lobby 2>&1)"
case "$got" in *"starting on the parser"*) ok "quickstart: bob reads it" ;; *) bad "quickstart: bob reads it" "$got" ;; esac
step "quickstart: alice claims" env KLATCH_NAME=alice klatch claim lobby src/parser.rs --reason "rewriting the tokenizer"
got="$(KLATCH_NAME=bob klatch claim lobby src/parser.rs 2>&1)" && bad "quickstart: bob's claim is refused" "$got" || ok "quickstart: bob's claim is refused"
step "quickstart: claims" env KLATCH_NAME=bob klatch claims lobby
step "quickstart: alice releases" env KLATCH_NAME=alice klatch release lobby src/parser.rs
step "quickstart: board" env KLATCH_NAME=bob klatch board lobby
if got="$(klatch doctor 2>&1)"; then ok "klatch doctor"; else bad "klatch doctor" "$got"; fi
printf '%s\n' "$got" | grep -iE "warn|fail|[0-9]+ ok" | sed 's/^/        /'

# admin acts need a terminal: drive one, with a throwaway passphrase that never leaves the container
cat > /tmp/at-a-terminal.py <<'PY'
import os, pty, select, sys, time
secret, argv = sys.argv[1], sys.argv[2:]
pid, fd = pty.fork()
if pid == 0:
    os.execvp(argv[0], argv)
seen, deadline = b"", time.time() + 60
while time.time() < deadline:
    if not select.select([fd], [], [], 1)[0]:
        continue
    try:
        chunk = os.read(fd, 1024)
    except OSError:
        break
    if not chunk:
        break
    sys.stdout.write(chunk.decode(errors="replace"))
    seen += chunk
    tail = seen.split(b"\n")[-1].lower()
    if b"passphrase" in tail and tail.rstrip().endswith(b":"):
        time.sleep(0.3)
        os.write(fd, secret.encode() + b"\n")
        seen += b"\n"
else:
    os.kill(pid, 9)
sys.exit(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]))
PY
secret="rehearsal-$(od -An -N12 -tx1 /dev/urandom | tr -d ' \n')"
step "admin init-passphrase at a terminal" python3 /tmp/at-a-terminal.py "$secret" klatch admin init-passphrase
step "admin lease-cap 300" python3 /tmp/at-a-terminal.py "$secret" klatch admin lease-cap 300
got="$(python3 /tmp/at-a-terminal.py "not-the-$secret" klatch admin lease-cap 301 2>&1)" && bad "a wrong passphrase is refused" "$got"
# refused by klatch for the passphrase, not merely a command that failed
case "$got" in *[Ww]rong*|*"does not match"*|*"not the passphrase"*|*incorrect*) ok "a wrong passphrase is refused" ;; *) bad "a wrong passphrase is refused" "$got" ;; esac
step "admin lease-cap --off" python3 /tmp/at-a-terminal.py "$secret" klatch admin lease-cap --off

if [ "$method" != cargo ]; then
  klatch-server daemon --socket "$HOME/k.sock" > daemon.log 2>&1 &
  daemon=$!
  for _ in 1 2 3 4 5 6 7 8 9 10; do [ -S "$HOME/k.sock" ] && break; sleep 1; done
  [ -S "$HOME/k.sock" ] && ok "daemon socket, mode $(stat -c %a "$HOME/k.sock")" || bad "daemon socket" "$(cat daemon.log)"
  kill -TERM "$daemon"; wait "$daemon" 2> /dev/null
  [ -e "$HOME/k.sock" ] && bad "SIGTERM removes the socket" || ok "SIGTERM removes the socket"
  rm -f daemon.log
fi

# UNINSTALL.md
step "klatch init --uninstall" klatch init --uninstall --scope both --yes
[ -e .claude/settings.local.json ] || [ -e "$HOME/.claude/settings.json" ] && bad "no settings file is left" || ok "no settings file is left"
got="$(klatch init --uninstall --scope both --yes 2>&1)"
case "$got" in *[Nn]othing*) ok "a second uninstall has nothing to remove" ;; *) bad "a second uninstall" "$got" ;; esac
case "$method" in
  pipx) step "pipx uninstall klatch" pipx uninstall klatch ;;
  installer) step "remove the binaries" rm "$HOME/.local/bin/klatch" "$HOME/.local/bin/klatch-server"; rm -f "$HOME/install.sh" ;;
  cargo) step "cargo uninstall klatch" cargo uninstall klatch --root "$HOME/.local" ;;
esac
step "remove the rooms (rm -r ~/.klatch)" rm -r "$HOME/.klatch"
step "remove the key directory" rm -r "${XDG_STATE_HOME:-$HOME/.local/state}/klatch"
left="$(find "$HOME" -iname '*klatch*' -not -path "$HOME/.cargo/*" -not -path "$HOME/.cache/*" 2> /dev/null)"
[ -z "$left" ] && ok "nothing named klatch is left in HOME" || echo "  note  left in HOME:" "$left"
exit "$fails"
