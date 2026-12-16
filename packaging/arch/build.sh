#!/bin/sh
# Builds the Arch package, as root in an Arch container, from the
# repository's top folder: packaging/arch/build.sh. The .pkg.tar.zst lands in
# dist/. It links the system's SDL 3 and FFmpeg.
set -eu
pacman -Syu --noconfirm --needed base-devel clang curl sdl3 ffmpeg
. packaging/rustup.sh
cargo build --release --locked

# makepkg won't run as root: it packs the staged files as a plain user.
staging=$(mktemp -d)
packaging/install-linux.sh target/release/karaoke-star "$staging/root"
cp packaging/arch/PKGBUILD "$staging/"
sed -i "s/^pkgver=.*/pkgver=$(packaging/version.sh)/" "$staging/PKGBUILD"
id builder >/dev/null 2>&1 || useradd --create-home builder
chown -R builder "$staging"
su builder -c "cd '$staging' && makepkg --nodeps --noconfirm"
mkdir -p dist
cp "$staging"/*.pkg.tar.zst dist/
