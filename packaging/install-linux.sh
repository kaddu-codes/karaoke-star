#!/bin/sh
# Lays out an installed Karaoke Star under a staging folder, for the
# Fedora, Arch and Debian packages and the AppImage:
#   packaging/install-linux.sh <binary> <staging folder> [prefix, default /usr]
set -eu
binary=$1
root=$2
prefix=${3:-/usr}
here=$(dirname "$0")
share=$root$prefix/share

install -Dm755 "$binary" "$root$prefix/bin/karaoke-star"
install -Dm644 "$here/karaoke-star.desktop" "$share/applications/karaoke-star.desktop"
install -Dm644 "$here/icons/karaoke-star.svg" "$share/icons/hicolor/scalable/apps/karaoke-star.svg"
for size in 48 64 128 256 512; do
    install -Dm644 "$here/icons/karaoke-star-$size.png" \
        "$share/icons/hicolor/${size}x$size/apps/karaoke-star.png"
done
# Our licence, the credits, and the licences of everything built in.
licences=$share/licenses/karaoke-star
install -Dm644 "$here/../LICENSE" "$licences/LICENSE"
install -Dm644 "$here/../CREDITS.md" "$licences/CREDITS.md"
install -Dm644 "$here/third-party-licenses.txt" "$licences/third-party-licenses.txt"
for licence in "$here"/../assets/fonts/*-OFL.txt; do
    install -Dm644 "$licence" "$share/licenses/karaoke-star/fonts/$(basename "$licence")"
done
install -Dm644 "$here/../assets/avatars/LICENSE" "$licences/fluent-emoji/LICENSE"
