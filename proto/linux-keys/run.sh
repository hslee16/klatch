#!/usr/bin/env bash
# Build the Linux key custody test images and run the key tests inside them (epic #387, #381).
#
# Usage: proto/linux-keys/run.sh [bus|locked|nobus|bare|alpine|kwallet|keepassxc|all] [--bench]
#   bus    a session bus and an unlocked gnome-keyring login collection (the Secret Service backend, for real)
#   locked the same bus, but the keyring is locked and there is no display to ask on
#   nobus  secret-tool installed, no session bus (a headless box: the key file fallback)
#   bare   no secret-tool at all
#   alpine     Alpine (musl) with a gnome-keyring and no `busctl`: locked, missing and unlocked keyring (#563). Its own
#              cache volumes. Not part of `all`.
#   kwallet    KWallet (ksecretd) as the Secret Service provider, on a virtual display (#563). Slow: it drives the
#              wallet wizard and unlock prompts with xdotool. Not part of `all`.
#   keepassxc  KeePassXC as the Secret Service provider, the same way (#563). Not part of `all`.
#   all    the four first variants, in that order (default)
#   KLATCH_KEYS_PLATFORM=linux/amd64 runs every image under that platform (emulated on an arm64 host, with its own
#          cache volumes). KLATCH_KEYS_KEYRING_ONLY=1 skips the encrypted and linux_headless suites, which take over
#          half an hour under emulation and do not touch the keyring.
#   KLATCH_KEYS_DOCKER_ARGS  extra `docker run` words, for example "--cpus 4 --memory 5g"
#   --bench  also measure key fetch and hook latency (#384) and print the numbers
#   clean    remove the images and cache volumes this made
#
# Docker only. The repository is mounted read-only; the build cache lives in two named volumes so a rerun is quick.
# No home directory and no environment variable of yours enters a container.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
variants=()
bench=0
for arg in "$@"; do
  case "$arg" in
    bus | locked | nobus | bare | alpine | kwallet | keepassxc) variants+=("$arg") ;;
    all) variants=(bus locked nobus bare) ;;
    --bench) bench=1 ;;
    clean)
      docker image rm -f klatch-linux-keys:bus klatch-linux-keys:nobus klatch-linux-keys:bare klatch-linux-keys:base \
        klatch-linux-keys:kwallet klatch-linux-keys:keepassxc klatch-linux-keys:alpine 2> /dev/null || true
      docker volume rm -f klatch-linux-keys-target klatch-linux-keys-registry klatch-linux-keys-target-amd64 \
        klatch-linux-keys-registry-amd64 klatch-linux-keys-target-alpine klatch-linux-keys-registry-alpine \
        klatch-linux-keys-target-alpine-amd64 klatch-linux-keys-registry-alpine-amd64 > /dev/null
      exit 0
      ;;
    -h | --help)
      sed -n '2,24p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "unknown argument: $arg" >&2
      exit 2
      ;;
  esac
done
[ "${#variants[@]}" -gt 0 ] || variants=(bus locked nobus bare)

command -v docker > /dev/null || { echo "docker is required" >&2; exit 1; }

# an emulated platform gets its own images tags and cache volumes, so it never reuses the native build
platform=()
suffix=""
if [ -n "${KLATCH_KEYS_PLATFORM:-}" ]; then
  platform=(--platform "$KLATCH_KEYS_PLATFORM")
  suffix="-${KLATCH_KEYS_PLATFORM##*/}"
fi
target_vol="klatch-linux-keys-target$suffix"
# extra `docker run` words, split on spaces on purpose
read -r -a extra <<< "${KLATCH_KEYS_DOCKER_ARGS:-}"
run_in() { # image, then the in-container arguments
  local image="$1" libc=""
  shift
  # musl and glibc builds never share a cache
  [ "$image" = alpine ] && libc="-alpine"
  # the container user owns the volumes' mount points, so a first run can write the caches
  docker run --rm --init ${platform[@]+"${platform[@]}"} ${extra[@]+"${extra[@]}"} \
    -v "$root:/src:ro" \
    -v "klatch-linux-keys-target$libc$suffix:/home/tester/target" \
    -v "klatch-linux-keys-registry$libc$suffix:/home/tester/.cargo/registry" \
    -e KLATCH_KEYS_KEYRING_ONLY="${KLATCH_KEYS_KEYRING_ONLY:-0}" \
    "klatch-linux-keys:$image$suffix" "$@"
}
build_image() {
  echo "=== building image klatch-linux-keys:$1$suffix"
  docker build -q "${platform[@]}" --target "$1" -t "klatch-linux-keys:$1$suffix" -f "$here/Dockerfile" "$here" > /dev/null
}

failed=0
for v in "${variants[@]}"; do
  image="$v"; [ "$v" = locked ] && image=bus
  build_image "$image"
  case "$v" in
    kwallet | keepassxc)
      # the provider image has no toolchain: build the test binaries in the base image into the shared volume first
      build_image bus
      echo "=== building the klatch test binaries for $v"
      if ! run_in bus bash /src/proto/linux-keys/in-container.sh build 0; then
        echo "=== FAILED: build for $v" >&2
        failed=1
        continue
      fi
      echo "=== observing $v and running the key tests against it"
      if ! docker run --rm --init "${platform[@]}" \
        -v "$root:/src:ro" \
        -v "$target_vol:/home/tester/target" \
        "klatch-linux-keys:$image$suffix" bash "/src/proto/linux-keys/probe-$v.sh"; then
        echo "=== FAILED: $v" >&2
        failed=1
      fi
      ;;
    *)
      echo "=== running the key tests: $v"
      if ! run_in "$image" bash /src/proto/linux-keys/in-container.sh "$v" "$bench"; then
        echo "=== FAILED: $v" >&2
        failed=1
      fi
      ;;
  esac
done
if [ "$failed" -eq 0 ]; then
  echo "=== all variants passed (kwallet and keepassxc only print what they observed; read the klatch test lines)"
else
  exit 1
fi
