#!/bin/sh
# Builds the Debian package, as root in a Debian container, from the
# repository's top folder: packaging/debian/build.sh. The .deb lands in dist/.
# It links the system's FFmpeg; SDL 3 is built in, since Debian's is older
# than the one the game is tested with.
set -eu
packaging/apt-deps.sh dpkg-dev \
    libavcodec-dev libavformat-dev libavutil-dev libswresample-dev libswscale-dev
. packaging/rustup.sh
cargo build --release --locked --features bundled-sdl

version=$(packaging/version.sh)
arch=$(dpkg --print-architecture)
staging=$(mktemp -d)
packaging/install-linux.sh target/release/karaoke-star "$staging"

# dpkg-shlibdeps names the packages holding the libraries the binary links.
work=$(mktemp -d)
mkdir -p "$work/debian"
printf 'Source: karaoke-star\n\nPackage: karaoke-star\nArchitecture: any\n' > "$work/debian/control"
depends=$(cd "$work" && dpkg-shlibdeps -O "$staging/usr/bin/karaoke-star" | sed -n 's/^shlibs:Depends=//p')

# Debian looks for the copyright here; the texts are with the others.
mkdir -p "$staging/usr/share/doc/karaoke-star"
cat > "$staging/usr/share/doc/karaoke-star/copyright" <<COPYRIGHT
Karaoke Star is free software: you can redistribute it and/or modify it
under the terms of the GNU General Public License as published by the Free
Software Foundation, either version 3 of the License, or (at your option)
any later version. See /usr/share/common-licenses/GPL-3.

The fonts, libraries and sounds built in, and their licences, are listed
in /usr/share/licenses/karaoke-star/.
COPYRIGHT

mkdir -p "$staging/DEBIAN"
cat > "$staging/DEBIAN/control" <<CONTROL
Package: karaoke-star
Version: $version-1
Architecture: $arch
Maintainer: Kaddu <21042873+kaddu-codes@users.noreply.github.com>
Depends: $depends
Section: games
Homepage: https://github.com/kaddu-codes/karaoke-star
Priority: optional
Installed-Size: $(du -sk "$staging" | cut -f1)
Description: lightweight karaoke game that plays UltraStar songs
 Karaoke Star plays UltraStar songs: notes, lyrics and video in time with
 the music, scored from up to four microphones. It works with a controller
 alone.
CONTROL
mkdir -p dist
dpkg-deb --build --root-owner-group "$staging" "dist/karaoke-star_${version}-1_$arch.deb"
