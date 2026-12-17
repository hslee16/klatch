# Test images for Linux key custody (epic #387, DESIGN section 32 item 51). Build and run through `run.sh`, which
# picks the target. Nothing here is shipped; the images exist so the keystore code meets a real Secret Service.
#
#   base    The official Rust image (Debian 12) and what klatch builds with (vendored SQLCipher needs perl and make). The
#           toolchain comes with the image: nothing downloads and runs an installer script (#1883).
#   bus     base plus dbus, gnome-keyring and secret-tool: a session bus and an unlocked login collection.
#   nobus   base plus secret-tool only: the command exists, there is no session bus and no keyring daemon.
#   bare    base alone: no secret-tool at all.
#   alpine  Alpine (musl) with dbus, gnome-keyring and secret-tool and no `busctl` (no systemd): the lock state has to
#           come from `dbus-send` (#563).
FROM rust:1-slim-bookworm AS base
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends build-essential perl pkg-config ca-certificates procps \
 && rm -rf /var/lib/apt/lists/*
RUN useradd --create-home --uid 1000 tester
USER tester
ENV HOME=/home/tester CARGO_HOME=/home/tester/.cargo CARGO_TARGET_DIR=/home/tester/target \
    PATH=/home/tester/.cargo/bin:$PATH
RUN mkdir -p /home/tester/target
# mount points the run script puts cache volumes on: made here so the volumes inherit this user as owner
RUN mkdir -p /home/tester/.cargo/registry
WORKDIR /src/proto

FROM base AS bus
USER root
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends dbus gnome-keyring libsecret-tools systemd \
 && rm -rf /var/lib/apt/lists/*
USER tester

FROM base AS nobus
USER root
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends libsecret-tools \
 && rm -rf /var/lib/apt/lists/*
USER tester

FROM base AS bare

FROM rust:1-alpine AS alpine
RUN apk add --no-cache bash build-base perl linux-headers dbus gnome-keyring libsecret procps
RUN adduser -D -u 1000 tester
USER tester
ENV HOME=/home/tester CARGO_HOME=/home/tester/.cargo CARGO_TARGET_DIR=/home/tester/target \
    PATH=/home/tester/.cargo/bin:/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN mkdir -p /home/tester/target /home/tester/.cargo/registry
WORKDIR /src/proto

# The two other Secret Service providers (#563). Neither has a Rust toolchain: run.sh builds the klatch test binaries in
# the base image into a shared volume and mounts it here, so what runs is the same code the other variants test. Both
# need a display (a virtual one, Xvfb) because their prompts and, for KeePassXC, the whole application are graphical.
#
#   kwallet     Debian unstable: ksecretd (KWallet's Secret Service, kwallet6 6.32 when measured). Debian 13 ships
#               kwallet6 6.13, which has no ksecretd and no org.freedesktop.secrets, so unstable is the one that can
#               answer. The tag floats; the probe prints the version it ran against.
#   keepassxc   Debian 13: KeePassXC 2.7.10 with its Secret Service integration switched on.
FROM debian:sid-slim AS kwallet
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends kwallet6 libsecret-tools dbus systemd xvfb xauth xdotool x11-utils \
      procps ca-certificates imagemagick \
 && rm -rf /var/lib/apt/lists/*
RUN useradd --create-home --uid 1000 tester
USER tester
ENV HOME=/home/tester CARGO_TARGET_DIR=/home/tester/target
WORKDIR /src/proto

FROM debian:trixie-slim AS keepassxc
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update -qq \
 && apt-get install -y -qq --no-install-recommends keepassxc libsecret-tools dbus systemd xvfb xauth xdotool x11-utils \
      procps ca-certificates adwaita-icon-theme imagemagick \
 && rm -rf /var/lib/apt/lists/*
RUN useradd --create-home --uid 1000 tester
USER tester
ENV HOME=/home/tester CARGO_TARGET_DIR=/home/tester/target
WORKDIR /src/proto
