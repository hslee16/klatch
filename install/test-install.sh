#!/bin/sh
# Tests for install.sh (#429). It builds a fake release on disk (an archive holding a stand-in `klatch`, and a
# SHA256SUMS) and points the installer at it with KLATCH_INSTALL_BASE_URL, so nothing touches the network.
#   install/test-install.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
installer="$here/install.sh"
work=$(mktemp -d "${TMPDIR:-/tmp}/klatch-install-test.XXXXXX")
trap 'rm -rf "$work"' EXIT
fails=0
pass() { printf '  ok    %s\n' "$1"; }
fail() { printf '  FAIL  %s\n' "$1"; fails=$((fails + 1)); }

# the installer fetches over https only (#1884), so the tests put a fake curl first on PATH. It is strict: it accepts exactly
# the options the installer is meant to pass (--proto =https, --proto-redir =https, --tlsv1.2 and -fsSL, in any order, and
# -o FILE), rejects any other option or a missing one with exit 97, serves only the urls under the base (KLATCH_INSTALL_BASE_URL,
# https://github.com/fake<dir>, or GitHub's own with FAKE_ROOT as the directory) from the disk and the release lookup (https://api.github.com/..., from
# FAKE_API_FILE), and fails like curl -f on a missing file or any other url. FAKE_NET_LOG, when set, records every call.
shimbin="$work/shim"; mkdir -p "$shimbin"
cat > "$shimbin/curl" <<'FAKE'
#!/bin/sh
[ -z "${FAKE_NET_LOG:-}" ] || printf 'curl %s\n' "$*" >> "$FAKE_NET_LOG"
proto=""; redir=""; tls=""; short=""; out=""; url=""; nurl=0
while [ $# -gt 0 ]; do
  case "$1" in
    --proto) proto="$2"; shift ;;
    --proto-redir) redir="$2"; shift ;;
    --tlsv1.2) tls=1 ;;
    -fsSL) short=1 ;;
    -o) out="$2"; shift ;;
    -*) echo "fake curl: unexpected option $1" >&2; exit 97 ;;
    *) url="$1"; nurl=$((nurl + 1)) ;;
  esac
  shift
done
[ "$proto" = "=https" ] || { echo "fake curl: --proto must be =https" >&2; exit 97; }
[ "$redir" = "=https" ] || { echo "fake curl: --proto-redir must be =https" >&2; exit 97; }
[ -n "$tls" ] || { echo "fake curl: no --tlsv1.2" >&2; exit 97; }
[ -n "$short" ] || { echo "fake curl: no -fsSL" >&2; exit 97; }
[ "$nurl" = 1 ] || { echo "fake curl: need exactly one url" >&2; exit 97; }
base="${KLATCH_INSTALL_BASE_URL:-https://github.com/hslee16/klatch/releases/download}"
case "$url" in
  "$base"/*) src="${FAKE_ROOT:-${base#https://github.com/fake}}${url#"$base"}" ;;
  https://api.github.com/repos/hslee16/klatch/releases?per_page=1) src="${FAKE_API_FILE:-/nonexistent}" ;;
  *) exit 22 ;;
esac
[ -f "$src" ] || exit 22
if [ -n "$out" ]; then cp "$src" "$out"; else cat "$src"; fi
FAKE
printf '#!/bin/sh\nexit 1\n' > "$shimbin/gh"   # not logged in, so no provenance check against the real GitHub
chmod 755 "$shimbin/curl" "$shimbin/gh"
PATH="$shimbin:$PATH"; export PATH

sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# a fake release for tag v0.1.0.dev1 (files are named for version 0.1.0-dev.1) and one target; the archive holds klatch and
# klatch-server, as every release archive does (#1236), unless a third argument says "no-server"
make_release() { # dir target [no-server]
  rel="$1/v0.1.0.dev1"; target="$2"; name="klatch-0.1.0-dev.1-$target"
  mkdir -p "$rel" "$1/stage/$name"
  printf '#!/bin/sh\necho "klatch 0.1.0-dev.1"\n' > "$1/stage/$name/klatch"
  chmod 755 "$1/stage/$name/klatch"
  if [ "${3:-}" != "no-server" ]; then
    printf '#!/bin/sh\necho "klatch-server 0.1.0-dev.1"\n' > "$1/stage/$name/klatch-server"
    chmod 755 "$1/stage/$name/klatch-server"
  fi
  echo MIT > "$1/stage/$name/LICENSE"; echo notices > "$1/stage/$name/THIRD-PARTY-LICENSES.txt"
  tar -czf "$rel/$name.tar.gz" -C "$1/stage" "$name"
  printf '%s  %s\n' "$(sha256 "$rel/$name.tar.gz")" "$name.tar.gz" > "$rel/SHA256SUMS"
}

run_install() { # dir [env assignments...]; installs into $dir/bin
  d="$1"; shift
  env KLATCH_LDD_OUTPUT="ldd (Ubuntu GLIBC 2.35-0ubuntu3.8) 2.35" "$@" KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION=v0.1.0.dev1 \
    KLATCH_INSTALL_DIR="$d/bin" KLATCH_OS=Linux KLATCH_ARCH=x86_64 sh "$installer" >"$d/out" 2>&1
}

# 1. the happy path
d="$work/t1"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu
if run_install "$d" && [ -x "$d/bin/klatch" ] && [ "$("$d/bin/klatch")" = "klatch 0.1.0-dev.1" ]; then pass "installs the verified binary and it runs"; else fail "happy path: $(cat "$d/out")"; fi
if grep -q "checksum" "$d/out"; then pass "says it checked the checksum"; else fail "no checksum message"; fi

# 2. a tampered archive is refused and nothing is installed
d="$work/t2"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu
echo tamper >> "$d/v0.1.0.dev1/klatch-0.1.0-dev.1-x86_64-unknown-linux-gnu.tar.gz"
if run_install "$d"; then fail "installed a tampered archive"; elif [ ! -e "$d/bin/klatch" ] && grep -qi "mismatch" "$d/out"; then pass "refuses a tampered archive and installs nothing"; else fail "tamper: $(cat "$d/out")"; fi

# 3. an archive that SHA256SUMS does not list is refused
d="$work/t3"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu
: > "$d/v0.1.0.dev1/SHA256SUMS"
if run_install "$d"; then fail "installed an unlisted archive"; elif [ ! -e "$d/bin/klatch" ]; then pass "refuses an archive with no checksum entry"; else fail "unlisted left a binary"; fi

# 4. an unsupported platform is refused with a message
d="$work/t4"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu
if env KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" KLATCH_OS=Plan9 KLATCH_ARCH=mips sh "$installer" >"$d/out" 2>&1; then fail "accepted Plan9"; elif grep -qi "unsupported" "$d/out"; then pass "refuses an unsupported platform"; else fail "platform message: $(cat "$d/out")"; fi

# 5. a failed install leaves an existing klatch exactly as it was
d="$work/t5"; mkdir -p "$d/bin"; make_release "$d" x86_64-unknown-linux-gnu
printf '#!/bin/sh\necho old\n' > "$d/bin/klatch"; chmod 755 "$d/bin/klatch"
echo tamper >> "$d/v0.1.0.dev1/klatch-0.1.0-dev.1-x86_64-unknown-linux-gnu.tar.gz"
run_install "$d" >/dev/null 2>&1
if [ "$("$d/bin/klatch")" = "old" ]; then pass "a refused upgrade keeps the old binary"; else fail "old binary was replaced"; fi

# 6. an upgrade replaces the binary
d="$work/t6"; mkdir -p "$d/bin"; make_release "$d" x86_64-unknown-linux-gnu
printf '#!/bin/sh\necho old\n' > "$d/bin/klatch"; chmod 755 "$d/bin/klatch"
if run_install "$d" && [ "$("$d/bin/klatch")" = "klatch 0.1.0-dev.1" ]; then pass "an upgrade replaces the binary"; else fail "upgrade: $(cat "$d/out")"; fi

# 7. it never asks for sudo, even if the directory cannot be written
d="$work/t7"; mkdir -p "$d/bin" "$d/fakebin"; make_release "$d" x86_64-unknown-linux-gnu
printf '#!/bin/sh\necho called > "%s/sudo-called"\nexit 1\n' "$d" > "$d/fakebin/sudo"; chmod 755 "$d/fakebin/sudo"
chmod 555 "$d/bin"
env PATH="$d/fakebin:$PATH" KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" \
  KLATCH_OS=Linux KLATCH_ARCH=x86_64 sh "$installer" >"$d/out" 2>&1; rc=$?
chmod 755 "$d/bin"
if [ "$rc" -ne 0 ] && [ ! -e "$d/sudo-called" ]; then pass "never calls sudo (an unwritable directory is an error)"; else fail "sudo or success: rc=$rc $(cat "$d/out")"; fi

# 8. it warns when the install directory is not on PATH
d="$work/t8"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu
run_install "$d" PATH="$shimbin:/usr/bin:/bin"
if grep -q "not on your PATH" "$d/out"; then pass "warns when the directory is not on PATH"; else fail "no PATH warning: $(cat "$d/out")"; fi

# 9. the arm and macOS names map to the release targets
for pair in "Darwin:arm64:aarch64-apple-darwin" "Darwin:x86_64:x86_64-apple-darwin" "Linux:aarch64:aarch64-unknown-linux-gnu" "Linux:amd64:x86_64-unknown-linux-gnu"; do
  os=${pair%%:*}; rest=${pair#*:}; arch=${rest%%:*}; target=${rest#*:}
  d="$work/t9-$os-$arch"; mkdir -p "$d"; make_release "$d" "$target"
  if env KLATCH_LDD_OUTPUT="ldd (GNU libc) 2.35" KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" KLATCH_OS="$os" KLATCH_ARCH="$arch" sh "$installer" >"$d/out" 2>&1 && [ -x "$d/bin/klatch" ]; then pass "$os $arch installs the $target archive"; else fail "$os $arch: $(cat "$d/out")"; fi
done

# 10. which Linux build: glibc 2.34 or later gets the dynamic build; older glibc, musl and an unknown libc get the static one
linux_pick() { # label ldd-text expected-target [extra env]
  label="$1"; ldd_text="$2"; want="$3"; shift 3
  d="$work/t10-$label"; mkdir -p "$d"; make_release "$d" "$want"
  if env KLATCH_LDD_OUTPUT="$ldd_text" "$@" KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" \
      KLATCH_OS=Linux KLATCH_ARCH=x86_64 sh "$installer" >"$d/out" 2>&1 && [ -x "$d/bin/klatch" ] && grep -q "$want" "$d/out"; then
    pass "Linux $label uses the $want archive"
  else
    fail "Linux $label: $(cat "$d/out")"
  fi
}
linux_pick glibc-2.35 "ldd (Ubuntu GLIBC 2.35-0ubuntu3.8) 2.35" x86_64-unknown-linux-gnu
linux_pick glibc-2.34 "ldd (GNU libc) 2.34" x86_64-unknown-linux-gnu
linux_pick glibc-2.36 "ldd (Debian GLIBC 2.36-9+deb12u7) 2.36" x86_64-unknown-linux-gnu
linux_pick glibc-2.31 "ldd (Ubuntu GLIBC 2.31-0ubuntu9.9) 2.31" x86_64-unknown-linux-musl
linux_pick glibc-2.9 "ldd (GNU libc) 2.9" x86_64-unknown-linux-musl
linux_pick alpine "musl libc (x86_64)
Version 1.2.4" x86_64-unknown-linux-musl
linux_pick unknown-libc "" x86_64-unknown-linux-musl
linux_pick forced-musl "ldd (GNU libc) 2.35" x86_64-unknown-linux-musl KLATCH_LIBC=musl
linux_pick forced-gnu "musl libc (x86_64)" x86_64-unknown-linux-gnu KLATCH_LIBC=gnu

# a bad KLATCH_LIBC is refused, and macOS ignores it
d="$work/t10-bad"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu
if env KLATCH_LIBC=uclibc KLATCH_LDD_OUTPUT="ldd (GNU libc) 2.35" KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" KLATCH_OS=Linux KLATCH_ARCH=x86_64 sh "$installer" >"$d/out" 2>&1; then fail "accepted KLATCH_LIBC=uclibc"; elif grep -q "KLATCH_LIBC must be gnu or musl" "$d/out" && ! grep -q "^klatch .* for " "$d/out"; then pass "refuses an unknown KLATCH_LIBC with a message"; else fail "wrong refusal: $(cat "$d/out")"; fi
d="$work/t10-mac"; mkdir -p "$d"; make_release "$d" aarch64-apple-darwin
if env KLATCH_LIBC=musl KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" KLATCH_OS=Darwin KLATCH_ARCH=arm64 sh "$installer" >"$d/out" 2>&1 && [ -x "$d/bin/klatch" ]; then pass "macOS ignores KLATCH_LIBC"; else fail "macOS with KLATCH_LIBC: $(cat "$d/out")"; fi

# 11. both binaries are installed, executable, and the new one runs (#1236)
d="$work/t11"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu
if run_install "$d" && [ -x "$d/bin/klatch" ] && [ -x "$d/bin/klatch-server" ] && [ "$("$d/bin/klatch-server")" = "klatch-server 0.1.0-dev.1" ]; then
  pass "installs klatch and klatch-server"
else
  fail "both binaries: $(cat "$d/out")"
fi
if grep -q "klatch-server" "$d/out"; then pass "says it installed klatch-server"; else fail "no klatch-server message: $(cat "$d/out")"; fi
if [ -n "$(find "$d/bin" -name '.klatch*' 2>/dev/null)" ]; then fail "left a temporary file in the install directory"; else pass "leaves no temporary file beside the binaries"; fi

# 12. an archive with no klatch-server installs nothing, not even klatch, and leaves an old install whole
d="$work/t12"; mkdir -p "$d/bin"; make_release "$d" x86_64-unknown-linux-gnu no-server
printf '#!/bin/sh\necho old\n' > "$d/bin/klatch"; chmod 755 "$d/bin/klatch"
if run_install "$d"; then
  fail "installed an archive without klatch-server"
elif [ "$("$d/bin/klatch")" = "old" ] && [ ! -e "$d/bin/klatch-server" ] && grep -q "klatch-server" "$d/out"; then
  pass "an archive without klatch-server installs nothing and keeps the old klatch"
else
  fail "no-server: $(cat "$d/out")"
fi

# 13. an upgrade replaces both, and a refused upgrade keeps both
d="$work/t13"; mkdir -p "$d/bin"; make_release "$d" x86_64-unknown-linux-gnu
for b in klatch klatch-server; do printf '#!/bin/sh\necho old\n' > "$d/bin/$b"; chmod 755 "$d/bin/$b"; done
if run_install "$d" && [ "$("$d/bin/klatch")" = "klatch 0.1.0-dev.1" ] && [ "$("$d/bin/klatch-server")" = "klatch-server 0.1.0-dev.1" ]; then
  pass "an upgrade replaces both binaries"
else
  fail "upgrade both: $(cat "$d/out")"
fi
d="$work/t13b"; mkdir -p "$d/bin"; make_release "$d" x86_64-unknown-linux-gnu
for b in klatch klatch-server; do printf '#!/bin/sh\necho old\n' > "$d/bin/$b"; chmod 755 "$d/bin/$b"; done
echo tamper >> "$d/v0.1.0.dev1/klatch-0.1.0-dev.1-x86_64-unknown-linux-gnu.tar.gz"
run_install "$d" >/dev/null 2>&1
if [ "$("$d/bin/klatch")" = "old" ] && [ "$("$d/bin/klatch-server")" = "old" ]; then pass "a refused upgrade keeps both old binaries"; else fail "refused upgrade replaced a binary"; fi

# 14. the uninstall guide removes both binaries
root=$(cd "$here/.." && pwd)
if grep -q 'rm ~/.local/bin/klatch ~/.local/bin/klatch-server' "$root/UNINSTALL.md"; then pass "UNINSTALL.md removes klatch-server with klatch"; else fail "UNINSTALL.md does not remove klatch-server"; fi

# 11. every kind of release number (#1234): the tag names the archive, the archive's version is SemVer, and only a
# pre-release gets the early pre-release warning. Rows: tag, SemVer version, whether the warning is expected.
for row in "v0.2.0a1 0.2.0-alpha.1 yes" "v0.2.0b2 0.2.0-beta.2 yes" "v0.2.0rc1 0.2.0-rc.1 yes" "v0.1.0.dev2 0.1.0-dev.2 yes" "v0.2.0 0.2.0 no"; do
  # shellcheck disable=SC2086
  set -- $row; tag=$1; ver=$2; warn=$3
  d="$work/t11-$tag"; mkdir -p "$d/stage/klatch-$ver-x86_64-unknown-linux-gnu" "$d/$tag"
  name="klatch-$ver-x86_64-unknown-linux-gnu"
  printf '#!/bin/sh\necho "klatch %s"\n' "$ver" > "$d/stage/$name/klatch"; chmod 755 "$d/stage/$name/klatch"
  printf '#!/bin/sh\necho "klatch-server %s"\n' "$ver" > "$d/stage/$name/klatch-server"; chmod 755 "$d/stage/$name/klatch-server"
  echo MIT > "$d/stage/$name/LICENSE"; echo notices > "$d/stage/$name/THIRD-PARTY-LICENSES.txt"
  tar -czf "$d/$tag/$name.tar.gz" -C "$d/stage" "$name"
  printf '%s  %s\n' "$(sha256 "$d/$tag/$name.tar.gz")" "$name.tar.gz" > "$d/$tag/SHA256SUMS"
  if env KLATCH_LDD_OUTPUT="ldd (GNU libc) 2.35" KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION="$tag" KLATCH_INSTALL_DIR="$d/bin" \
      KLATCH_OS=Linux KLATCH_ARCH=x86_64 sh "$installer" >"$d/out" 2>&1 && [ "$("$d/bin/klatch")" = "klatch $ver" ] && grep -q "^klatch $ver for " "$d/out"; then
    pass "tag $tag installs $name.tar.gz"
  else fail "tag $tag: $(cat "$d/out")"; fi
  if grep -q "early pre-release" "$d/out"; then got=yes; else got=no; fi
  if [ "$got" = "$warn" ]; then pass "tag $tag: pre-release warning is '$warn'"; else fail "tag $tag: warning expected '$warn', got '$got'"; fi
done
d="$work/t11-bad"; mkdir -p "$d"
for tag in v0.2.0-gamma.1 v0.2.0alpha1 0.2.0a1 v1; do
  if env KLATCH_INSTALL_BASE_URL="https://github.com/fake$d" KLATCH_VERSION="$tag" KLATCH_INSTALL_DIR="$d/bin" KLATCH_OS=Linux KLATCH_ARCH=x86_64 KLATCH_LIBC=gnu sh "$installer" >"$d/out" 2>&1; then fail "accepted the tag $tag"
  elif grep -q "cannot read a version from the tag" "$d/out"; then pass "refuses the tag $tag with a message"; else fail "tag $tag refusal: $(cat "$d/out")"; fi
done

# 12. https only at run time (#1884): curl gets the https-only options on both fetch paths, curl is required, and a base
# that is not plain https is refused before any download.
d="$work/t12"; mkdir -p "$d"; make_release "$d" x86_64-unknown-linux-gnu; : > "$d/net"
printf '[{"tag_name": "v0.1.0.dev1"}]\n' > "$d/api.json"
if env FAKE_NET_LOG="$d/net" FAKE_API_FILE="$d/api.json" FAKE_ROOT="$d" KLATCH_INSTALL_DIR="$d/bin" \
    KLATCH_LDD_OUTPUT="ldd (GNU libc) 2.35" KLATCH_OS=Linux KLATCH_ARCH=x86_64 sh "$installer" >"$d/out" 2>&1 && [ -x "$d/bin/klatch" ]; then pass "installs through the release lookup with the fake curl"; else fail "lookup install: $(cat "$d/out") $(cat "$d/net")"; fi
flags="--proto =https --proto-redir =https --tlsv1.2 -fsSL"
lookup_url="https://api.github.com/repos/hslee16/klatch/releases?per_page=1"
archive_url="https://github.com/hslee16/klatch/releases/download/v0.1.0.dev1"
if grep -qF "curl $flags $lookup_url" "$d/net" && [ "$(grep -cF "$lookup_url" "$d/net")" = 1 ]; then pass "the release lookup (fetch_stdout) carries the https-only options"; else fail "lookup call: $(cat "$d/net")"; fi
if grep -q "^curl $flags $archive_url/.*\.tar\.gz -o " "$d/net"; then pass "the archive download (fetch) carries the https-only options"; else fail "archive call: $(cat "$d/net")"; fi
# curl missing: the script stops before any download and says to install curl
basic="$work/t12-basic"; mkdir -p "$basic"
for t in sh uname mktemp rm mkdir cat printf grep head tail cut tr sed id dirname basename date ldd awk cp; do
  p=$(command -v "$t" 2>/dev/null) && [ -x "$p" ] && ln -sf "$p" "$basic/$t"
done
d="$work/t12-nocurl"; mkdir -p "$d"; : > "$d/net"
fakebase="https://github.com/fake$d"
if env PATH="$basic" FAKE_NET_LOG="$d/net" KLATCH_INSTALL_BASE_URL="$fakebase" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" \
    KLATCH_OS=Linux KLATCH_ARCH=x86_64 KLATCH_LIBC=gnu sh "$installer" >"$d/out" 2>&1; then fail "ran without curl"
elif [ ! -s "$d/net" ] && grep -q "needs curl" "$d/out" && grep -q "wget is not supported" "$d/out"; then pass "without curl it stops before any download and says to install curl (wget is not supported)"
else fail "no curl: $(cat "$d/out")"; fi
# bases that are refused (no download is tried) and bases that are accepted (the download is tried)
nl=$(printf '\nx'); nl=${nl%x}; cr=$(printf '\rx'); cr=${cr%x}; ctl=$(printf '\001x'); ctl=${ctl%x}; esc=$(printf '\033x'); esc=${esc%x}
n=0
for base in "http://github.com/x" "file:///tmp/x" "ftp://github.com/x" "/tmp/x" "https" "https:" "https:x" "https:/x" "https:\\x" \
    "https://@evil" "https://u:p@evil" "https:///x" "https:// x" "https://x${nl}http://y" "https://x${cr}" "https://x/${nl}" "https://github.com/x@y" "https://github.com/x${ctl}y" "https://github.com/x${esc}"; do
  n=$((n + 1)); d="$work/t12-refuse-$n"; mkdir -p "$d"; : > "$d/net"
  if env FAKE_NET_LOG="$d/net" KLATCH_INSTALL_BASE_URL="$base" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" \
      KLATCH_OS=Linux KLATCH_ARCH=x86_64 KLATCH_LIBC=gnu sh "$installer" >"$d/out" 2>&1; then fail "accepted the base $(printf '%s' "$base" | od -c | head -1)"
  elif [ ! -s "$d/net" ] && grep -qi "https url" "$d/out"; then pass "refuses the base number $n before any download"
  else fail "base number $n: net=$(cat "$d/net") out=$(cat "$d/out")"; fi
done
for base in "https://github.com/nothing" "https://github.com:8443/nothing" "https://localhost/a/b"; do
  d="$work/t12-ok-$(printf '%s' "$base" | tr -c '[:alnum:]' _)"; mkdir -p "$d"; : > "$d/net"
  env FAKE_NET_LOG="$d/net" KLATCH_INSTALL_BASE_URL="$base" KLATCH_VERSION=v0.1.0.dev1 KLATCH_INSTALL_DIR="$d/bin" \
    KLATCH_OS=Linux KLATCH_ARCH=x86_64 KLATCH_LIBC=gnu sh "$installer" >"$d/out" 2>&1 || true
  if grep -q "^curl " "$d/net" && ! grep -qi "https url" "$d/out"; then pass "accepts the https base $base (and tries the download)"; else fail "base $base: $(cat "$d/out")"; fi
done

# 13. the fake curl is itself pinned (#1926): each loosening of it (an option dropped from the required set, an unknown option or a
# second url accepted, any url served, exit 0 on a missing file) would let the installer lose a flag unseen, so each bad call
# must be refused and the good call served
fk="$work/t13"; mkdir -p "$fk/root/rel"; printf 'hello\n' > "$fk/root/rel/f"
fb="https://github.com/fake$fk/root"
fake="$shimbin/curl"
good="--proto =https --proto-redir =https --tlsv1.2 -fsSL"
# shellcheck disable=SC2086
if [ "$(env KLATCH_INSTALL_BASE_URL="$fb" "$fake" $good "$fb/rel/f" 2>/dev/null)" = hello ]; then pass "the fake curl serves a call with every required option"; else fail "fake curl refuses the good call"; fi
fake_refuses() { # label expected-status args...
  label="$1"; want="$2"; shift 2
  env KLATCH_INSTALL_BASE_URL="$fb" "$fake" "$@" >/dev/null 2>&1; got=$?
  if [ "$got" = "$want" ]; then pass "the fake curl refuses $label"; else fail "fake curl on $label: exit $got, wanted $want"; fi
}
fake_refuses "a call without --proto" 97 --proto-redir =https --tlsv1.2 -fsSL "$fb/rel/f"
fake_refuses "--proto =http" 97 --proto =http --proto-redir =https --tlsv1.2 -fsSL "$fb/rel/f"
fake_refuses "a call without --proto-redir" 97 --proto =https --tlsv1.2 -fsSL "$fb/rel/f"
fake_refuses "--proto-redir =http" 97 --proto =https --proto-redir =http --tlsv1.2 -fsSL "$fb/rel/f"
fake_refuses "a call without --tlsv1.2" 97 --proto =https --proto-redir =https -fsSL "$fb/rel/f"
fake_refuses "a call without -fsSL" 97 --proto =https --proto-redir =https --tlsv1.2 "$fb/rel/f"
# shellcheck disable=SC2086
fake_refuses "an unknown option" 97 $good -k "$fb/rel/f"
# shellcheck disable=SC2086
fake_refuses "a call with no url" 97 $good
# shellcheck disable=SC2086
fake_refuses "a call with two urls" 97 $good "$fb/rel/f" "$fb/rel/f"
# shellcheck disable=SC2086
fake_refuses "a url outside the base" 22 $good "https://evil.example/rel/f"
# shellcheck disable=SC2086
fake_refuses "a missing file" 22 $good "$fb/rel/missing"

echo
if [ "$fails" -eq 0 ]; then echo "all install tests passed"; else echo "$fails install test(s) failed"; exit 1; fi
