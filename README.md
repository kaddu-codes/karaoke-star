# Karaoke Star

A lightweight karaoke game that plays your [UltraStar](https://usdx.eu/format/) songs. Sing with up to four microphones, alone or in duets, from the sofa with nothing but a controller. It runs on Linux and Windows.

![The Jukebox theme's start screen: a record turns under a rainbow arch while the song's notes pass by](docs/screenshots/jukebox-start.png)

## What it does

- **Plays UltraStar songs** (`.txt` with audio, cover, background and video), with notes and lyrics locked to the music.
- **A visualiser** for songs without a video: shapes and colours that move with the music, like the media players of the Windows XP days.
- **Up to four singers**, each with their own mic, colour and difficulty (Easy, Medium or Hard). Duets give each part its own lane.
- **Scores the singing** from the pitch you hit, with golden notes, stars, highlights and a crown for the winner. Profiles keep personal bests and each song's record.
- **Controller first.** Every screen works with a PlayStation, Xbox, Nintendo, Steam or Wii controller, and the buttons on screen look like the ones in your hands. A keyboard works too.
- **Finds songs in any script.** Type Latin letters to find Japanese, Korean or Cyrillic titles.
- **Three looks:** Clean, Arcade and Jukebox.
- **Kind to your library.** It never writes to song folders. A song's lyric timing can be fixed in the game, and the fix is stored in the game's own database.
- **Evens out loudness**, if you like, so quiet and loud songs play at the same volume.
- **Light and quick.** Written in Rust with SDL 3 and FFmpeg. When nothing on screen moves, it doesn't redraw.
- **In English and German.**

## Screenshots

| | |
|---|---|
| ![The song list in the Jukebox theme, records peeking out from behind the covers](docs/screenshots/jukebox-songs.png) | ![Singing Daisy Bell in the Jukebox theme](docs/screenshots/jukebox-singing.png) |
| Jukebox: the song list | Jukebox: singing |
| ![The results: the singer's score, stars and highlight](docs/screenshots/jukebox-results.png) | ![The song list in the Clean theme](docs/screenshots/clean-songs.png) |
| Jukebox: results | Clean: the song list |
| ![A duet of Scarborough Fair in the Clean theme](docs/screenshots/clean-singing.png) | ![The Arcade theme's start screen with a city skyline at sunset](docs/screenshots/arcade-start.png) |
| Clean: a duet | Arcade: the start screen |
| ![Singing さくら さくら in the Arcade theme](docs/screenshots/arcade-singing.png) | ![Choosing singers for a duet in the Jukebox theme: each player picks a profile, a part and a difficulty](docs/screenshots/jukebox-players.png) |
| Arcade: lyrics in Japanese | Jukebox: who's singing |

## Install

Download the file for your system from the [releases](https://github.com/kaddu-codes/karaoke-star/releases).

| System | File | How |
|---|---|---|
| Fedora 44 or 45 | `karaoke-star-…fc44.x86_64.rpm` or `…fc45…` | `sudo dnf install ./karaoke-star-*.rpm` |
| Arch | `karaoke-star-…-x86_64.pkg.tar.zst` | `sudo pacman -U karaoke-star-*.pkg.tar.zst` |
| Debian 13 | `karaoke-star_…_amd64.deb` | `sudo apt install ./karaoke-star_*.deb` |
| Any other Linux | `Karaoke_Star-…-x86_64.AppImage` | Make it executable (`chmod +x`), then run it |
| Windows 10 or 11 | `Karaoke_Star-…-windows-x64-setup.exe` | Run the installer, or unpack the `.zip` anywhere |

**Fedora:** Fedora's own FFmpeg can't play H.264 or AAC, which most song videos use. Switch to the full FFmpeg from [RPM Fusion](https://rpmfusion.org):

```
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf swap ffmpeg-free ffmpeg --allowerasing
```

**Windows:** the installer isn't signed yet, so Windows SmartScreen asks first: choose "More info", then "Run anyway". The game needs a graphics driver with Vulkan, which current drivers from AMD, Intel and NVIDIA all have.

## Getting started

1. Start Karaoke Star and press Start (or Enter).
2. Open Settings (the Menu button), go to Library and controls, and add the folder that holds your UltraStar songs. Subfolders are searched too.
3. Pick a song, choose who's singing, and sing.

Karaoke Star doesn't come with songs. UltraStar songs are plain text files next to the song's audio; many people write and share them.

| Action | Controller | Keyboard |
|---|---|---|
| Choose | A / ✕ | Enter |
| Back | B / ○ (hold on the start screen to quit) | Esc |
| Search | X / □ | / |
| Surprise me | Y / △ | F5 |
| Previous or next tab | LB / RB | Page Up / Page Down |
| Previous or next letter | LT / RT | Ctrl + Page Up / Page Down |
| Pause, settings | Start / Menu | F10 |
| Move | D-pad or left stick | Arrow keys |

The settings can swap A and B, as on Nintendo controllers.

**Wii Remote and mouse.** On Linux, a Wii Remote connected over Bluetooth works as a controller, and with a sensor bar it points at the menus as on the Wii: point at something and press A. Pointing highlights; only pressing chooses. 1 and 2 search and surprise, minus and plus change tabs, and Home pauses. A Wii Remote Plus (or one with Motion Plus) points more smoothly. To scroll a long list, hold the pointer near its top or bottom edge: the nearer the edge, the faster. If the pointer doesn't reach the edges of your screen, set it up under Settings › Library and controls › Wii Remote pointer: point at two targets and press A at each. That screen also shows whether the remote sees the bar's lights. The mouse points too: click to choose, right-click to go back, and scroll to move.

If the pointer never shows and the log says "not allowed to read", your system doesn't let you read the remote's camera. A udev rule fixes that, for example `/etc/udev/rules.d/70-wiimote.rules` with:

```
SUBSYSTEM=="input", ATTRS{name}=="Nintendo Wii Remote*", TAG+="uaccess"
```

## Building from source

You need Rust (stable, from [rustup](https://rustup.rs)), Clang, SDL 3 and FFmpeg with their development files. On Fedora:

```
sudo dnf install SDL3-devel ffmpeg-devel clang-devel pkgconf-pkg-config
cargo run --release
```

`cargo test` runs the tests. `cargo run -- check <folder>` reports problems in a folder of songs without opening a window. If your system's SDL 3 is older than 3.4, build with `--features bundled-sdl` to compile SDL in.

Packages are built by GitHub Actions; [`packaging/README.md`](packaging/README.md) says how, and how to build one yourself. The design lives in [`docs/SPEC.md`](docs/SPEC.md).

## Licence

Karaoke Star is free software under the [GNU General Public License, version 3 or later](LICENSE). You may use, share and change it; if you share a changed version, share its source under the same licence.

It's built on the work of many others: fonts, sounds, SDL, FFmpeg and about 140 Rust libraries. They're all in [CREDITS.md](CREDITS.md).
