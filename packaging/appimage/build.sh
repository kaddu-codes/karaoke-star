#!/bin/sh
# Builds the AppImage, as root in an Ubuntu 22.04 container (old enough
# that it runs on most distributions), from the repository's top folder:
# packaging/appimage/build.sh. The .AppImage lands in dist/.
# SDL 3 is built in. FFmpeg comes from BtbN's LGPL builds, which need only
# glibc 2.28, and travels inside next to the binary.
set -eu
# BtbN rebuilds daily and deletes old builds, so this takes the newest 9.1.
FFMPEG_BUILD=ffmpeg-n9.1-latest-linux64-lgpl-shared-9.1
APPIMAGETOOL_VERSION=1.9.1
APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0

packaging/apt-deps.sh
. packaging/rustup.sh

work=$(mktemp -d)
curl -sSfL -o "$work/ffmpeg.tar.xz" \
    "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/$FFMPEG_BUILD.tar.xz"
tar xf "$work/ffmpeg.tar.xz" -C "$work"
ffmpeg=$work/$FFMPEG_BUILD

# The binary finds FFmpeg in ../lib beside it. An RPATH (not RUNPATH) also
# serves the FFmpeg libraries when they look for each other.
FFMPEG_DIR=$ffmpeg \
RUSTFLAGS='-C link-arg=-Wl,--disable-new-dtags,-rpath,$ORIGIN/../lib' \
    cargo build --release --locked --features bundled-sdl

version=$(packaging/version.sh)
app=$work/AppDir
packaging/install-linux.sh target/release/karaoke-star "$app"
mkdir -p "$app/usr/lib"
# Only the libraries the game uses, under the names it asks for
# (libavcodec.so.63).
for name in avcodec avformat avutil swresample swscale; do
    for lib in "$ffmpeg/lib/lib$name.so".[0-9]*; do
        case $lib in
        *.so.*.*) ;;
        *) cp -L "$lib" "$app/usr/lib/" ;;
        esac
    done
done
install -Dm644 "$ffmpeg/LICENSE.txt" "$app/usr/share/licenses/karaoke-star/ffmpeg/LICENSE.txt"
ln -s usr/bin/karaoke-star "$app/AppRun"
cp packaging/karaoke-star.desktop "$app/"
cp packaging/icons/karaoke-star-256.png "$app/karaoke-star.png"

curl -sSfL -o "$work/appimagetool" \
    "https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-x86_64.AppImage"
echo "$APPIMAGETOOL_SHA256  $work/appimagetool" | sha256sum -c -
chmod +x "$work/appimagetool"
mkdir -p dist
# No FUSE in a container: the tool unpacks itself instead.
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 VERSION=$version \
    "$work/appimagetool" --no-appstream "$app" "dist/Karaoke_Star-$version-x86_64.AppImage"
