#!/bin/sh
# Installs what building on Debian or Ubuntu needs, with SDL built from
# source (the `bundled-sdl` feature): SDL leaves out any backend whose
# headers are missing, so this is the list from SDL's README-linux.
set -eu
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends \
    build-essential ca-certificates cmake curl file libclang-dev ninja-build pkg-config xz-utils \
    libasound2-dev libpulse-dev libpipewire-0.3-dev \
    libx11-dev libxext-dev libxrandr-dev libxcursor-dev libxfixes-dev libxi-dev \
    libxss-dev libxtst-dev libxkbcommon-dev libdrm-dev libgbm-dev libgl1-mesa-dev \
    libgles2-mesa-dev libegl1-mesa-dev libwayland-dev wayland-protocols libdecor-0-dev \
    libdbus-1-dev libibus-1.0-dev libudev-dev liburing-dev "$@"
