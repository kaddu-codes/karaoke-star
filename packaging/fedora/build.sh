#!/bin/sh
# Builds the Fedora package, as root in a Fedora container, from the
# repository's top folder: packaging/fedora/build.sh. The .rpm lands in dist/.
# It links the system's SDL 3 and FFmpeg: Fedora's own FFmpeg lacks H.264
# and AAC, RPM Fusion's (same library names) has them.
set -eu
dnf install -y --setopt=install_weak_deps=False \
    gcc clang-devel pkgconf-pkg-config curl rpm-build \
    SDL3-devel libavcodec-free-devel libavformat-free-devel libavutil-free-devel \
    libswresample-free-devel libswscale-free-devel
. packaging/rustup.sh
cargo build --release --locked

version=$(packaging/version.sh)
staging=$(mktemp -d)
packaging/install-linux.sh target/release/karaoke-star "$staging"
rpmbuild -bb packaging/fedora/karaoke-star.spec \
    --define "ks_version $version" \
    --define "ks_staging $staging" \
    --define "_rpmdir $PWD/dist"
find dist -name '*.rpm' -exec mv {} dist/ \;
