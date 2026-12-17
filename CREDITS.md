# Credits

Karaoke Star stands on a lot of other people's work. Thank you all.

## Fonts

Built into the program, each under the [SIL Open Font License 1.1](https://openfontlicense.org). The licence texts are in `assets/fonts/`.

| Font | By | Used for |
|---|---|---|
| [Figtree](https://github.com/erikdkennedy/figtree) | Erik Kennedy and the Figtree Project Authors | Clean theme and most text |
| [Lilita One](https://fonts.google.com/specimen/Lilita+One) | Juan Montoreano | Arcade theme |
| [Righteous](https://fonts.google.com/specimen/Righteous) | Brian J. Bonislawsky (Astigmatic) | Jukebox theme |
| [Monoton](https://fonts.google.com/specimen/Monoton) | Vernon Adams | Jukebox title |

## Sounds

Every sound effect comes from the [Kaino Free SFX Library](https://kaino.dev/library/sfx), which dedicates its sounds to the public domain (CC0 1.0). No credit is needed, and they get one anyway. `assets/sounds/README.md` lists which sound is which.

## Profile pictures

The animals are from Microsoft's [Fluent Emoji](https://github.com/microsoft/fluentui-emoji), Flat style, under the MIT licence. `assets/avatars/README.md` lists which is which; the licence text is beside them.

## Libraries

- [SDL 3](https://libsdl.org) (zlib licence) does the window, graphics, sound, microphones and controllers, including the controller database that makes so many pads work.
- [FFmpeg](https://ffmpeg.org) (LGPL 2.1 or later) decodes the songs' audio and video. The AppImage and the Windows build carry [BtbN's LGPL builds](https://github.com/BtbN/FFmpeg-Builds) of it as separate libraries. FFmpeg's source is at [ffmpeg.org/download](https://ffmpeg.org/download.html) and the build scripts at BtbN's page. The Linux packages use the system's FFmpeg.
- About 140 Rust libraries, among them [cosmic-text](https://github.com/pop-os/cosmic-text) (text and font fallback), [pitch-detection](https://github.com/alesgenova/pitch-detection) (the McLeod pitch method), [rusqlite](https://github.com/rusqlite/rusqlite) and [SQLite](https://sqlite.org), [rtrb](https://github.com/mgeier/rtrb), [image](https://github.com/image-rs/image), [ffmpeg-next](https://github.com/zmwangx/rust-ffmpeg), [sdl3-rs](https://github.com/vhspace/sdl3-rs), [any_ascii](https://github.com/anyascii/anyascii) and [serde](https://github.com/serde-rs/serde). Every one, with its licence text, is listed in [`packaging/third-party-licenses.txt`](packaging/third-party-licenses.txt).

## Songs and the format

- The [UltraStar](https://usdx.eu/format/) song format, and the [UltraStar Deluxe](https://usdx.eu) project, whose behaviour Karaoke Star follows where the format leaves things open.
- [UltraStar Deluxe](https://github.com/UltraStar-Deluxe/USDX), [Performous](https://performous.org) and [Vocaluxe](https://github.com/Vocaluxe/Vocaluxe), the karaoke games that came first and showed the way.
- Everyone who writes UltraStar songs and shares them.

The songs in the screenshots are public-domain tunes with lyrics from before 1930. Their notes, backing tracks and covers were made for the screenshots.

## Building and packaging

- [Rust](https://www.rust-lang.org) and its tools.
- [AppImage](https://appimage.org) and [appimagetool](https://github.com/AppImage/appimagetool).
- [Inno Setup](https://jrsoftware.org/isinfo.php), by Jordan Russell and Martijn Laan, for the Windows installer.
- [winresource](https://github.com/BenjaminRi/winresource), for the Windows program icon.
