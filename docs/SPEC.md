# Karaoke Star specification

Version 1, December 2026. The name is "Karaoke Star", `karaoke-star` in file names and commands. Keep it in one constant (`APP_NAME`).

## 1. What we are building

A karaoke game for people who already have UltraStar songs and find the existing programs poor on Linux. It plays the song with its music video, scrolls the notes at their pitch height, listens to up to four microphones and scores the singing.

**Goals**

- Native on Linux (Wayland first, X11 works too). The development machine runs Fedora with KDE Plasma. Windows builds too, from the same code (see Packaging below).
- Light: see the budgets in section 12.
- Everything works from a sofa with a controller.
- Calm to look at, with a few effects that mean something.

**Not in version 1:** song editor, online features, accounts, phone app, vocal separation, macOS builds.

**Designed for:** a library of about 250 songs and growing, with English, German, Japanese, Korean and Cyrillic titles. Two separate USB microphones of the same model. PlayStation, Xbox, Nintendo and Steam controllers, and Wii Remotes with a sensor bar.

## 2. Technology

| Job | Choice | Notes |
|---|---|---|
| Window, input, audio I/O | `sdl3` 0.23 | Its README warns of gaps. Drop to `sdl3::sys` where needed |
| Drawing | SDL3 GPU API | Vulkan backend on Linux. Shaders written in GLSL, compiled to SPIR-V |
| Audio and video decoding | `ffmpeg-next` 9.1 | One decoder for both. In maintenance mode, so wrap it thinly |
| Text | `cosmic-text` 0.19 | Shaping and font fallback for Japanese, Korean and Cyrillic |
| Pitch detection | `pitch-detection` 0.3 | McLeod method |
| Thread-to-thread audio | `rtrb` | Lock-free ring buffer |
| Database | `rusqlite` 0.44, `bundled` | |
| Cover and avatar images | `image` 0.25 | Only jpeg, png, webp and bmp features |
| Text encodings | `encoding_rs` | Old songs are often CP1252 |
| Romanising | `any_ascii`, `unicode-normalization` | Not good enough for kanji, see section 9 |
| Files and settings | `serde`, `toml`, `directories` | |
| Errors and logs | `anyhow`, `thiserror`, `tracing`, `tracing-subscriber` | `tracing-subscriber` with `env-filter` prints the logs; `RUST_LOG=debug` shows more |

These versions were checked in December 2026 and resolve together on stable Rust.

**Shaders:** keep GLSL in `shaders/`, compile with `glslc`, and commit the `.spv` files so that a normal build needs no shader compiler.

### Setup on Fedora

Fedora's own FFmpeg leaves out H.264 and AAC, which most song videos use. RPM Fusion has the full version.

```
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf swap ffmpeg-free ffmpeg --allowerasing
sudo dnf install SDL3-devel ffmpeg-devel clang-devel pkgconf-pkg-config glslc vulkan-tools vulkan-validation-layers
```

Package names change between releases, so check with `dnf search` if one is missing. Rust comes from rustup, stable channel.

`ffmpeg-next` version numbers follow FFmpeg's. If the build fails, compare with `pkg-config --modversion libavcodec` and pin a matching crate version. If Fedora's SDL3 is too old for the crate, use our `bundled-sdl` feature.

### Packaging

GitHub Actions (`.github/workflows/build.yml`) builds every package. Run it by hand, or push a tag `v<version>` that matches `Cargo.toml`, which also makes a release. Each Linux build is a script in `packaging/` run in that distribution's container; `packaging/README.md` says how to run one locally.

| Package | Built on | SDL 3 | FFmpeg |
|---|---|---|---|
| Fedora `.rpm` | Fedora 44 and 45 | the system's | the system's (RPM Fusion's for H.264 and AAC) |
| Arch `.pkg.tar.zst` | Arch | the system's | the system's |
| Debian `.deb` | Debian 13 | built in (Debian's is 3.2) | the system's |
| AppImage | Ubuntu 22.04 | built in | BtbN's LGPL build, inside |
| Windows installer and `.zip` | Windows, MSVC | built in | BtbN's LGPL build, DLLs beside the program |

"Built in" is the `bundled-sdl` feature: SDL from source, linked statically, with every backend loaded at run time. Fonts, themes, sounds and shaders are inside the binary, so a package is the binary, `packaging/karaoke-star.desktop`, the icons and the font licences. On Windows SDL runs on Vulkan, since our shaders are SPIR-V; a release build opens no console, so the test commands print nothing there.

## 3. Code layout

```
src/
  main.rs            start-up, argument parsing, the `add-folder` command
  game.rs            the game loop: songs → players → singing → results → songs
  avatars.rs         the built-in profile pictures: Fluent Emoji animals on their backgrounds (pure)
  lib.rs             the modules below as a library, used by main.rs and tests
  check.rs           the `check` command
  play.rs            the `play` command: a song's audio and the clock, for testing
  sing.rs            the `sing` command: one song and its results, mics and levels from the command line
  mics.rs            the `mics` command: lists the mics and shows what each one hears
  strings.rs         all interface text in English; strings/german.rs has the German
  testsong.rs        the generated test song (`make-test-song`)
  results_demo.rs    the `results-demo` command: the results screen with made-up scores
  widgets_demo.rs    the `widgets` command: a test screen for controllers and the shared widgets
  app.rs             SDL, window and GPU start-up, shared by the game and `play`
  crown.rs           who wears the travelling crown                  (pure)
  mictest.rs         "Test mics": the beeps, and each mic's delay, pitch and overload from what it heard (pure)
  devshot.rs         for development: KS_SHOT=file.ppm KS_KEYS=Confirm,wait:2,Down presses those actions 250 ms apart, then saves the window as a picture and quits
  song/              UltraStar parser, beat timing, voices            (pure)
  scoring/           hits, points, stars, highlights                  (pure)
  search/            normalising, romanising, matching, sorting       (pure)
  visualiser.rs      the visualiser: spectrum, waveform and scenes for its shaders (pure)
  palette.rs         the visualiser's colours from a song's cover (pure)
  clock.rs           song position derived from the audio device
  media/             FFmpeg: audio decoder, video decoder
  audio/             output mixer, sound effects player, beat finder, the visualiser's tap, microphone capture, pitch workers
  sound.rs           which sound effect goes with what, and the built-in sounds (pure)
  tune.rs            a song's notes in seconds, for the start screen (pure)
  gpu/               device, pipelines, texture atlas, text, particles
  input/             actions, hold to repeat, the stick, controller glyphs
  ui/                focus navigation; shared widgets: button, segmented control, slider, switch, side navigation, settings row, hint bar, the name dialog
  screens/           start, songs, players, sing, pause, results, settings
  library/           folder scan, cache, cover thumbnails
  store/             database, settings file, profiles and scores in memory, the store thread
  theme.rs           loads themes/*.toml
  ui/neon.rs         rainbow, frame, cabinet, glows, bubbles, scene shapes
  ui/motion.rs       easing, things coming in, focus rings gliding
shaders/  themes/  assets/fonts/  tests/fixtures/
```

**Threads:** main (input and drawing), SDL audio callback, one decoder each for audio and video, one worker per microphone, one library scanner, one for thumbnails and pictures, one store writer.

**Screens:** each with `update(actions, dt)` and `draw()`; `game.rs` decides which one shows. The pause menu belongs to the singing screen (`screens/sing/pause.rs`) and draws over it, frozen. The settings screen edits a copy of the settings; the game applies each change at once and saves the file on the store thread when the screen closes.

## 4. UltraStar songs

Official format documents: <https://github.com/UltraStar-Deluxe/format>. Read "Unversioned" and "v1" before writing the parser. Most real songs are unversioned and break some rules. **Be generous when reading.**

### Headers we use

`#TITLE`, `#ARTIST`, `#BPM` and an audio file are required. A song without them is skipped and reported. Keys are case-insensitive.

| Header | Meaning |
|---|---|
| `#AUDIO`, `#MP3` | Audio file. `#AUDIO` wins if both exist |
| `#VOCALS`, `#INSTRUMENTAL` | Separate tracks. If both load, play them together instead of the main file |
| `#BPM` | Beats per minute, see below |
| `#GAP` | Milliseconds from the start of the audio to beat 0 |
| `#VIDEO`, `#VIDEOGAP` | Video file and its offset, see below |
| `#COVER`, `#BACKGROUND` | Images |
| `#START`, `#END` | Play only this part. `#START` is in **seconds**, `#END` in **milliseconds** |
| `#PREVIEWSTART` | Seconds. Without it use `#MEDLEYSTARTBEAT`, else a quarter into the song |
| `#P1`, `#P2`, `#DUETSINGERP1`, `#DUETSINGERP2` | Names of the duet parts |
| `#YEAR`, `#GENRE`, `#LANGUAGE`, `#EDITION`, `#TAGS`, `#CREATOR` | For search and display |
| `#RELATIVE` | Old relative timing. Support it, see below |

Format 2.0 is a draft that changes several units to milliseconds. If `#VERSION` starts with `2`, follow the v2 document.

### Body

```
: 0 4 7 Hel        type, start beat, length in beats, pitch, text
* 4 8 9 lo         golden
- 14               end of line
F 16 4 0 (hey)     freestyle, never scored
R 20 4 0 yo        rap, timing only
G 24 4 0 yeah      golden rap
P1 / P2            following notes belong to this voice
E                  end of song
```

Keep spaces inside the text: a leading or trailing space separates words. `~` continues the previous syllable.

### Timing

```
seconds_per_beat = 15 / BPM                  (the file's BPM is implicitly multiplied by 4)
note_start       = GAP / 1000 + start_beat * seconds_per_beat
```

**Pitch** is in semitones relative to C4: 0 = C4 = MIDI note 60.

**Relative timing** (`#RELATIVE:yes`). Each voice keeps an offset `rel` in beats. A note starts at `rel + start_beat`. A line break `- a b` sits at `rel + a`, then `rel` grows by `b`. The format document starts `rel` at the value of `#GAP`, which mixes milliseconds with beats. **Follow UltraStar Deluxe:** `rel` starts at 0 and `#GAP` applies as usual. Without `#RELATIVE`, the second number of `- a b` is ignored.

**Video position.** The format document and UltraStar Deluxe disagree. The document says a positive `#VIDEOGAP` delays the video. UltraStar Deluxe's code does the opposite, `video_time = VIDEOGAP + audio_time`, and songs are made and tested with that program. **Follow UltraStar Deluxe.** When `video_time` is negative, show the fallback background. This lives in one function with a comment, and is worth confirming with real songs.

### Things real files do

- UTF-8 with or without a byte order mark, or CP1252/CP1250. Use `#ENCODING` if present, otherwise try UTF-8, then CP1252.
- Decimal commas in numbers (`#BPM:312,5`).
- CR, LF or CRLF line endings, blank lines, stray spaces, text after `E`.
- File names whose upper or lower case doesn't match the disk. Try an exact match, then ignore case.
- Absolute paths or `..` in file headers. Ignore them.
- Missing cover, video or background. All optional.
- No audio file but a video with sound. Then play the video's sound.

`karaoke-star check <folder>` prints one line per problem with file and line number, then a summary. It was the first useful tool, milestone 1.

- **Error** (song skipped): `#TITLE`, `#ARTIST` or a usable `#BPM` missing, no notes, no sound at all (no audio file and no video to take it from), or an empty `Song.txt` next to other files of the same name (an unfinished download).
- **Warning** (song plays): lines skipped, unknown note types read as freestyle, duplicate headers (the last wins, like UltraStar Deluxe), a guessed encoding, notes out of order, missing cover, background, vocals or instrumental files.
- A missing video is only counted in the summary, because a whole library without videos would otherwise flood the report.
- Other `.txt` files (a readme, a link list) are counted and ignored.
- Exit code 0 when every song can be played, 1 when some were skipped, 2 for wrong arguments.

## 5. Playback and sync

**The song position comes from the audio device.** The mixer counts the frames it hands to the device. `clock.rs` turns that count, minus the device's buffered amount, into seconds. Because the count moves in steps, the display interpolates between updates with a monotonic timer and corrects small errors gradually. Position never jumps backwards during normal play.

**Latency:** the device's buffer size is the estimate of how long samples take to be heard (21 ms with PipeWire on the development machine). If notes turn out early or late against the speakers, the estimate needs a correction.

**Testing without the game:** `karaoke-star play <song.txt>` plays a song in an empty window and logs the position every second. Space pauses, the arrow keys seek 5 s, Home restarts, V toggles the original singer. `tests/playback.rs` checks the same on SDL's silent dummy driver. `tests/playback_real_device.rs` measures the clock on the real output in silence (`cargo test --release -- --ignored`).

**Mixer:** 48 kHz stereo float. Music, vocals and the preview have their own volume. "Original singer" controls the `#VOCALS` track and is greyed out for songs without separate tracks.

**Same loudness** (on by default): every song, its preview too, plays at about -14 LUFS. Each song's integrated loudness (ITU-R BS.1770: K-weighted, 400 ms blocks, gated at -70 LUFS and 10 LU below the mean) and its loudest sample are measured when the library is scanned, with the beats (section 8, "Songs"). A song's gain scales all its tracks: down as far as needed, up at most 12 dB and never past its loudest sample reaching full scale. Songs with separate tracks are measured by their instrumental. A song not measured yet, and the `sing` command, play as they are.

**Video** is decoded on its own thread into a small queue of frames. The main thread shows the newest frame whose time is at or before the video position.

- Start simple: decode, copy planes to GPU textures, convert YUV to RGB in a shader. Respect the colour matrix and range.
- Late frames are dropped. If it falls more than 0.5 s behind, seek.
- Cap the upload at 1080p.
- Add hardware decoding (VA-API) only if measurements show a need.
- Hide the decoder behind a small interface: `open`, `seek`, `frame_at(time)`.
- If the codec is missing, use the fallback and say once which codec is missing and that RPM Fusion has it.

**Background modes:** Video, Visualiser, Picture (`#BACKGROUND`, else a blurred cover), Plain (theme colour). In Video, a song without a video, or with one that can't be played, shows the visualiser; with sparkles off, where nothing should move by itself, it shows the picture. Until a video starts, the picture shows. Unless Video is on, the video file is not opened at all, except when it supplies the sound. `V` cycles the modes during a song, skipping a mode the song has no files for, and Visualiser where Video already shows it. The choice can be remembered per song.

**Visualiser:** moving shapes made from the music, in the manner of the media players of the early 2000s. Eight scenes take turns, 26 s each with a 4 s fade, starting with one picked by the song's title: smoke (the waveform across the screen), orbits (ten comets, each with its part of the sound), bars (a spectrum with falling peaks), aurora (three curtains of light), tunnel (a ring), fireworks, flower (six petals) and spiral (three arms). Each step draws the last picture again, zoomed, turned and faded, with the music on top: that makes the trails.

- It follows the audio clock: the decoder thread keeps the last 2 s of decoded music (the first track's), and the main thread looks at the 43 ms around the song's position. The audio callback has no part in it.
- It moves in steps of 1/60 s of song time, at most 4 per frame drawn, so it looks the same on any display and stands still when the song is paused.
- It answers to the music: hits of the kick, snare and hi-hat, each heard as a jump above the average of its part of the sound, measured against the biggest jumps of late; and the energy, how loud the song is now beside its loudest. A kick pushes the trails outwards and the picture closer, and sends up a firework. Everything moves slower and smaller in quiet parts. The screen never flashes as a whole.
- Hits throw sparks off the scene's own shapes, in its colours and with its trails. The sparkles setting decides how many: all, a third or none.
- Trails are drawn at 1024x576 in 16-bit floats, the bars at the window's own size. Dimming works as on a video, and it is calmer behind the lyrics.
- Colours and brightness are theme data (`[visualiser]`). No gold: that means golden notes.
- With "Colours from the cover" on (the default), the colours are the song's cover's: its three strongest that are clearly different. White and grey count as colours, so a black-and-white cover gives white and grey light. Black can't shine: a cover with much of it gives a black ground, any other a very dark shade of its strongest colour. Hues are made equally vivid and bright, and gold moves to orange or lime. A cover with fewer than three gives shades of its own, never hues it doesn't have. A missing or unreadable cover keeps the theme's colours. It is read on a worker thread.
- A GPU that can't draw it gets the plain background and one log line.

**Lead-in:** the first note always comes at least 3 s after singing starts, so singers see it coming. A song whose first note (of any part, at or after `#START`) is sooner gets silence first: the mixer plays it like the music and the clock runs from below the start, so notes, lyrics, mics and scoring follow the audio clock as always. The video holds its first frame until the music begins. "Restart song" gives the lead-in again. The song list's preview and `play` have none.

**Resume after pause:** count down 3, 2, 1 with the song still paused, then play on from exactly where it was paused. No rewind, so nothing is sung twice. The count runs on frame time because song time doesn't move during it.

## 6. Microphones and pitch

- Up to four mics, one per player, each opened as its own recording stream, mono, 48 kHz.
- Each mic runs on its own clock. Timestamp incoming blocks against the song clock and correct drift. Never assume that two mics stay aligned.
- Window of 2048 samples, step of 480 samples (10 ms). Search 70 to 1100 Hz.
- Below the sensitivity threshold, the result is "no voice". Above it but with a clarity under 0.7, it is "sound without a pitch": enough for rap notes, not for sung ones. (At 0.8 a deep voice with some breath in it lost a third of its steps.)
- A median filter over 3 to 5 results removes single-frame jumps.
- Before the median, a result about a whole octave from the last one is moved back to that octave: the detector sometimes locks onto a harmonic.
- McLeod's method as the paper describes it: correct each peak for the window (a plain implementation makes low notes look unclear), then take the first peak close to the best one. A fixed clarity threshold loses deep voices and lets overtones win.
- `midi = 69 + 12 * log2(freq / 440)`.
- Subtract the mic's delay before comparing with notes. Each mic has its own, kept by name (default 120 ms): wireless, USB and built-in mics differ by tens of milliseconds.

**Test mics** (Settings › Microphones) measures them. Twelve beeps of 0.3 s, a second apart, on six notes from C3 to E5, play through the normal song output, and every open mic listens. The beeps go through the same path as a song, so what is measured is exactly the delay a song needs. For each mic:

- **Delay:** where each beep starts in what the mic heard. The detector's loudness is for a 2048-sample window; while a beep fills it, the energy rises in a straight line, so the start is read where it crosses 16% of the beep's energy (40% of its loudness), early enough that room echoes add little. The median over the beeps heard, rounded to 5 ms, becomes the mic's delay. Fewer than half heard: no result and no change, with a hint (speakers, not headphones; the mic near them).
- **Pitch:** the median error of the notes read, in cents, an octave error ignored. Within 15 cents is "in tune". A mic whose real sample rate differs from the one it reports reads every note sharp or flat by the same amount (44.1 kHz read as 48 kHz is 147 cents sharp).
- **Overload:** more than a tenth of the beeps' steps with a sample at full scale means it clips. **Faint:** the beeps under -34 dB. **Unsteady:** the middle half of the delays spread over 25 ms.

A distortion figure is not given: through a speaker and a room it would mostly measure the speaker. The test needs speakers; Back or Stop ends it.
- The voice is not played through the speakers.

**Two identical mics.** Two mics of one model may have the same name. SDL reports names but may not report the USB port. If the port is available, remember it. If not, keep the last assignment and rely on the swap button and "sing into your mic". Players are chosen by mic name (section 8, Microphones), so two mics of one name can't be told apart that way: the first in the system's order gets the player chosen, the other the first free one, and "Swap the two identical mics" trades them.

What was found: SDL gives only a name (PipeWire's node description), no port or serial. PipeWire's device has `device.bus-path`, which for USB includes the port, and `/dev/snd/by-path` names cards the same way. Whether SDL's devices can be matched to PipeWire's reliably is still open: check with both mics plugged in.

**Testing without the game:** `karaoke-star mics` lists the mics with a number each and shows each one's level and note live, so you can tell which is which by singing into one. Until player selection exists, `karaoke-star sing <song.txt> --mics 2,3` picks mics by those numbers, first is P1, and `--difficulty hard` or `--difficulty easy,hard` sets the difficulty for everyone or by player (Medium otherwise); without it every mic except controllers' sings, including ones plugged in during the song. `tests/mic_dummy.rs` runs the whole path on SDL's silent dummy driver.

Never pick a controller's built-in microphone automatically. PlayStation 5 controllers have one.

Mics can be plugged in or out at any time.

## 7. Scoring

A perfect performance is 10,000 points: 9,000 for notes and 1,000 for lines. Each voice is scored against its own notes, so duet parts with different lengths are fair.

**Hit or not,** for each 10 ms step inside a note:

- Compare pitch without octaves: `d = min((sung - target) mod 12, (target - sung) mod 12)`.
- Normal and golden notes hit when `d` is within the tolerance: **Easy 2.5, Medium 1.5, Hard 0.5** semitones. This is what UltraStar Deluxe does: it rounds the sung pitch to a semitone and then allows 2, 1 and 0, which reaches half a semitone further than the numbers say.
- Rap notes hit whenever there is sound above the sensitivity, with or without a clear pitch: speech often has none.
- Ignore the first 60 ms of a note, at most a quarter of it, because pitch is unstable there. Ignore the last 40 ms too, at most a quarter, because singers already move on to the next consonant or breath there.

`fraction` = hit steps / counted steps.

```
weight: normal 1, golden 2, rap 1, golden rap 2, freestyle 0
note_points = 9000 * (length * weight / sum(length * weight)) * fraction
line_points = 1000 / lines * clamp(line_fraction / 0.9, 0, 1)
```

- `line_fraction` is the weighted average over the line. Lines with only freestyle notes don't count. The bonus is in proportion, as in UltraStar Deluxe, and full from 90%.
- With `#START` or `#END`, only notes inside the played part count.
- Keep full precision and round once at the end.
- **Note list:** a note counts as hit at a fraction of 0.5 or more. A line is "perfect" at 0.9 or more.

**Stars:** `min(5, score / 1800)`, partly filled, so the fifth is full at 9,000. Colour shows the difficulty: Easy bronze, Medium silver, Hard gold.

**Winner:** highest score, whatever the difficulty. Equal scores share the win. Nobody wins with 0 points. With four players in a duet song, P1+P2 play against P3+P4 and both winners get a crown. Alone, the crown appears only for a new personal best.

**Best result for a song:** highest difficulty first, then most points.

**Highlight,** one per player, the best that applies and not given to two players: all golden notes hit, longest streak of hit notes, best line, best long note, strongest finish, most improved. Players choose in order of score. What applies: every golden note hit; a streak of 5 or more; a line at 90% or more; a note of 1 s or longer at 80% or more; the last three lines at 80% or more on average (only in songs with more than three lines); most improved: at least 500 points more than the player's last time on this song, and only for whoever improved most.

All of this lives in `scoring/` as pure functions with tests: perfect singer, silent singer, one octave off, one semitone off at each difficulty, freestyle and rap, uneven duet parts.

## 8. Screens

Design size is 1280x720. Scale everything by `min(width / 1280, height / 720)` and extend backgrounds and the note area to fill other shapes. Check 1280x800 (Steam Deck), 1920x1080 and 3840x2160.

Flow: **start → songs → players → singing → results → songs**. Settings open from songs, pause from singing. A new screen slides in from the side it comes from (a step on in the flow from the right) and fades up out of the ground colour (the theme's `screen_fade`, 0.3 s, and `screen_slide`).

**Nothing just appears.** Dialogs, the pause menu and its "are you sure" come in (`motion_in`, 0.26 s) and their dim fades. Settings pages slide in from the right, the on-screen keyboard from the left, the players' cards one after another, and a newly selected song's details rise a little (`motion_small`). Focus rings glide to their new place (`motion_glide`, 0.12 s). All of it eases out and comes from `ui/motion.rs`; the times and distances are theme data.

### Start (`01`)

The logo mark (`assets/logo/`, made from `design/icon/`) and the title, pulsing "Press Start", "Hold B to quit". A melody of bars in the player colours scrolls behind, sung by a marker, with sparkles on golden notes. With the preview on, a random song from the library plays from its preview point (at the preview volume, another when it ends), its name shows under the melody, and the melody is that song's notes, timed by its audio clock; the logo, the title and "Press Start" pulse to its beat. Until it has been read (or with the preview off) the design's tune loops. Confirm or Start continues, and the song list opens on the song playing, which plays on. Holding Back for a second quits; a line under the hint fills while it is held, and a short press does nothing. The library loads meanwhile. After 5 idle minutes in the song list, return here. The `sing` command skips this screen.

The scene behind (Clean: hills, moon and a lamp post; Arcade: rays, sun and skyline) is theme data: `[start]` lists rectangles, circles, polygons, ridges and lines in design units, stretched to fill wider or taller windows. The same icon is the window icon. Jukebox adds arches of neon tubes, an arch window and soft glows as scene shapes, bubbles rising in the arch (with full sparkles only), and its title in Monoton on two lines.

### Themes

Three are built in: Clean, Arcade and Jukebox (`themes/*.toml`, chosen under Look). Every key of `clean.toml` is required. Jukebox's extras are optional, so a theme without them looks as before, and a section that won't read is left out with one log line:

- `title_font`: the start title's font, if not `font`.
- `[rainbow]`: colours flowing slowly along the frame, the line above bottom bars (`bar_top_line = true`) and the song's progress (`progress = true`). Never on notes, trails or lyrics.
- `[frame]`: a neon tube along the left, top and right edges, over everything but the start screen: glow, rainbow tube, white core. Menus move in by `content_padding`. It is drawn as a rounded-rectangle outline in the shader, in strips that don't overlap.
- `[cabinet]`: the menus' background: faint slats and a warm glow from top and bottom.
- `[button_glow]`: a glow behind accent buttons.
- Sparkle shape `bubble`: a ring with a highlight that rises.
- `[sing] scene` and `[results] scene`: shapes behind a plain song and the result cards. With a results scene, losing cards darken instead of fading.
- `[records]`: vinyl records, drawn by one function (`ui/records.rs`) as a shader shape from the distance to the centre: black disc, fine grooves that fade out below 2 px, a thin rim, two still light streaks, a label (the song's cover cut to a circle, or red with a gold ring and a pale mark) and the hole. Only the label turns, once in 1.8 s, speeding up and slowing to a stop in 0.4 s; with sparkles off records don't turn. Records turn on frame time: they are decoration, not song time. Where they are:
  - Start: 340 across at (640, 656), label 42%, the playing song's cover. It turns while the music plays; when the song changes it slows down while the label fades to the next cover (0.5 s, once that has loaded) and speeds up again. The note bars and the marker that sings them pass in front of it, the marker in the middle as in the other themes; the song's title and artist stand at the bottom right and "Hold B to quit" at the bottom left.
  - Song list and search: one behind every cover, 94% of its size, 12 px showing on the right. The selected one slides out to 46 px in 0.25 s while its cover moves 6 px left, above its neighbour and under its own cover, and turns while its preview plays (always with previews off). The grid keeps 46 px free on the right for it. The bottom bar has a 64 px one half out of the cover, turning with it.
  - Singing and pause: 46 px right of the title, the song's cover on it, turning while the song plays.
  - Results: 158 px behind each avatar, the label in the player's colour; the winners' records turn once the crown has landed.

Sparkles "subtle" make the rainbow flow at half speed; "off" stops everything in the theme moving, while the colours stay. Brightness changes always fade.

### Songs (`02`, `03`)

- Cover grid sorted by title, one section per letter with a sticky letter on the left. Ignore "The", "A" and "An" when sorting. `#` holds digits and symbols. After Z come あ, 한 and Я for Japanese, Korean and Cyrillic.
- A to Z strip on the right. LT and RT jump by section.
- Filters: All, Duets, With video, Not sung yet. LB and RB switch them.
- Each cover shows title, artist, a Duet label and the stars of the best result by anyone.
- The bottom bar shows the selected song, its best score with name and level, Surprise me and Sing.
- After 0.6 s on a song, its preview fades in. Sing swells a little on its beat, coming in with the sound.
- The preview plays on in the settings (except during "Test mics") and on the players screen, until the song starts.
- **Beats are found when the library is scanned.** After the scan, the library thread reads each song's audio (about 0.2 s a song, resting while a song is sung), measures its loudness (section 5) and tracks its beats over the whole song (dynamic programming over the rises below, at the tempo found; a song whose tempo isn't steady has none). They are kept in the database by audio file, size and time, so only new or changed files are read again. The selection ring swells and glows on these beats, and so do Sing, Start on the player screen, the start screen and everything else that pulses. A song not analysed yet falls back to the live estimate below.
- **The beat** comes from the music, not the song file: the files' BPM is usually twice the tempo, and GAP marks the first sung note, not a downbeat. The decoder thread measures how sharply the sound rises every 10 ms (bass and overall) and, once a second, finds in the last 8 seconds the repeat that fits best (70 to 180 BPM, leaning towards 120; a slow result is checked against twice and one and a half times its tempo) and where that grid lands. A new estimate close to the last moves the grid only part of the way. Music without a clear beat doesn't pulse. Beats are in song time, so they are shown by the audio clock like everything else.
- Only visible covers are in GPU memory (64 slots of 256 px). Thumbnails are cached on disk at 256 px. A song without a cover gets a coloured tile with its first letter, the colour picked by the song.
- A plays the song, Y picks a random one (clearing the search), X opens the keyboard, Menu (F10) opens the settings. B clears the search first; with no search it goes back to the start screen. A settings button sits at the top right of the header, after the song count; moving right past the last filter reaches it.
- Up from the top row goes to the header: search field, keyboard button, filter chips.

**On-screen keyboard:** A to Z, 0 to 9, Space, Delete, on the left with live results on the right. Keys that lead to no result are dimmed and skipped. On the keyboard A types, B deletes (and closes it when the search is empty), X adds a space, Y closes it. A real keyboard can type at any time; `/` opens the search, Backspace deletes.

### Players (`04`)

One card per connected mic: slot colour and shape, picture, name with arrows, best score on this song, duet part, difficulty, live level bar. Empty slots say "Plug in a mic to join".

- Controls: P1's name is focused at first. ←→ change the focused row: the singer, the duet part, the difficulty (stopping at Easy and Hard). A moves on: name, part, difficulty, then the next player's name, and after the last player to Start. ↑↓ move between rows, LB RB to the same row on the next card.
- A profile can be used once, Guest any number of times. "Sitting out" ignores a mic.
- The last line-up is preselected. Difficulty comes from the profile.
- Default duet parts: two players take parts 1 and 2. With three or four, P1 and P2 take part 1, the others part 2. The part row shows the parts by their singers' names (`#P1`, `#P2` or `#DUETSINGERP1`, cut to fit), "Part 1" when the file names none. Hide the part row for normal songs. In a duet, each part that someone sings gets a lane.
- Mics open when a song is picked, so the level bars move here. A mic sitting out stays open for the next song, ignored.
- Y names a new singer for the focused card: a dialog with an on-screen keyboard (A to Z, Ä, Ö, Ü, ß, 0 to 9, dash, dot; Done stands out in the accent colour; A types, B deletes or closes, X space, Menu done; on a real keyboard Enter is done and Esc cancels). Names are unique, ignoring case. A new profile gets the next built-in picture (18 animals from Fluent Emoji, each on a background from where it lives) and Medium. Changing a profile's difficulty here keeps it. Renaming, own pictures and deleting are in Settings › Profiles.

### Singing (`05`)

- Notes scroll right to left at constant speed. The "now" line is at 25% of the width. Default 200 px per second at 1280 wide (about 4.8 s ahead), Slow 150, Fast 270.
- Height is pitch. Within a song, one semitone is always the same distance (a line every 2 semitones), and the range is fixed for the whole song. Each lane sizes its semitone so the whole range of its part fits: 20 px at 1280x720 at most, smaller for a wider song, with the note bars (26 px in Clean, 34 in Arcade and Jukebox) shrinking in step down to 18 and 22. A very short note is at least half as wide as its bar is high. Only below 5 px (a range of about 32 semitones in a half-height lane; 5 of 265 parts in the test library) does the view glide slowly between lines instead.
- What is sung is drawn as blocks on the note grid, like the notes: one pitch per beat (the median of its 10 ms steps), moved to the octave nearest the note so deep voices stay on screen, then rounded to a semitone. Beats at the same semitone in one note join into one block. A voice just past the half-way point between two semitones stays on the semitone it had, so it doesn't flicker.
- **Snapping:** within the tolerance of the note (the singer's difficulty's), the block is drawn on the note in the full player colour, so the bar fills while it is hit. Off the note, it sits on its own semitone, fainter. Rap notes fill whenever there is sound above the sensitivity. Nothing is drawn for freestyle notes or between notes.
- The marker sits on the "now" line at the current sung pitch on the grid, also between notes, so singers can find the next note. Blocks are drawn up to a short, measured time behind the newest pitch, so they grow evenly although pitch arrives in bursts. Missed notes stay dim. There is no red flash and no buzzer.
- Golden notes fill in gold while hit, not the player colour. Sparkles stream from the marker while hit, and burst when the whole note (90% of its steps) was hit.
- The live score sits above each lane: "P1 4,840", in a lighter tint of the player colour; singers sharing a lane sit side by side.
- Rap and freestyle notes get a different, hatched look.
- **Syllables on the notes** (a setting; on in Arcade and Jukebox) are inside the bars, 20 px, white with a dark edge, over the coloured fill and under the marker. One longer than its bar goes on past the end, and shrinks down to 13 px if it would reach the next note.
- With a video, picture or the visualiser behind, Clean lays a shade with soft edges over the note area. Arcade and Jukebox have a panel there anyway.
- Lyrics stand still at the bottom: current line, next line below. Syllables light up when sung. A tag shows who sings: a name or "Together".
- Duet lyrics share that one area, in time order. A line both parts sing with the same words at the same time is one line, "Together". When the parts sing different words at the same time, the later one shows as the next line while it is sung.
- In breaks over 6 s the note area fades out. It returns 3 s before the next note.
- **Skipping:** an intro of 10 s or more before the first note (of any part, from `#START`) shows "Skip intro" with its button (Confirm) at the bottom right of the empty note area. Confirm jumps to 3 s before the first note, as the lead-in does. After the last note, 10 s or more of music left shows "Skip outro" from a second after that note; Confirm ends the song and shows the results. Each goes away when skipping would save less than 2 s, and fades in and out. Breaks in the middle can't be skipped.
- Lyrics are shown without UltraStar's `~` (a held vowel).
- Jukebox draws the cabinet and faint arches (`[sing] scene`) behind a plain background. Its neon frame stays at 62% and brightens to full while anyone hits a golden note, fading over 0.25 s.
- Arcade puts the song title at the top right, gives the lyrics a drop shadow, lifts the active syllable, puts names and scores in tags of the player colour, rings the marker, shows "Perfect!" after a perfect line, and draws its sparkles as stars. All of it is theme data (`[sing]`), not a theme check.

**Lanes:** never more than two.

| Singers | Normal song | Duet |
|---|---|---|
| 1 | one tall lane | one tall lane with the chosen part |
| 2 | two lanes | two lanes, one per part |
| 3 or 4 | two lanes, up to two singers each | two lanes, one per part |

Two singers in one lane share the notes. Each has their own marker and blocks: the first singer's blocks fill the upper half of the bar, the second's the lower half.

Marker shapes: P1 circle, P2 rounded square, P3 triangle, P4 diamond.

### Pause (`06`)

Any controller can pause, with Pause or Back. Resume, Restart song, Change players, Quit to songs. The last three ask first, with Cancel selected. Beside them: background, dimming (0 to 80%), sparkles, original singer (greyed out without a `#VOCALS` track), and lyric timing for this song in 25 ms steps, up to 2 s either way. Losing the controller used last or an active mic also pauses, and says what was lost. B (or Menu) resumes.

- Lyric timing moves notes, lyrics and scoring against the sound; video stays on the sound. It is stored per song in `song_overrides`, never in the song folder. The other values are the settings themselves: changed here, they are saved when the menu closes.
- Restart song keeps the same singers and mics. Change players goes to the players screen with every mic. The `sing` command has no Change players.
- The testing aid of seeking with Left and Right while singing is gone; `V` still cycles the background.

### Results (`07`)

| Time | What happens |
|---|---|
| 0.6 s | All scores rise at the same speed, stars fill with them |
| 3.4 s | The last one stops, short pause |
| 4.1 s | The crown drops onto the winner's avatar, bounces, lands at 4.65 s with sparkles |
| 4.65 s | "Mika wins!", "Won by 120", highlights, personal best and song record |
| 5.1 s | Buttons work: Next song (selected), Sing again, Change players, Show note list |

Cards show the singer's name and picture, and "New personal best" when it is one (the first time on a song isn't). The line under the title says when someone set a new record for the song. The `sing` command has no profiles: its cards show "Player 1" and the marker shape, and "Change players" is left out. A player alone gets "Well sung!", or "No singing was heard" at 0 points; alone, the crown comes with a personal best. `karaoke-star results-demo [1-4] [clean|arcade|jukebox]` shows the screen with made-up scores, for trying it without singing.

The sung song's preview plays from its preview point (at the preview volume) while the results show; Sing again stops it. Each star flashes, glows and bursts into sparkles as it fills, with the star sound.

Confirm during the count skips to the crown. "Show note list" folds a panel down from all cards with notes, golden notes and perfect lines, each with hits and points. A guest's card says "Guest, not saved". Guests with points are offered "Save to a profile": the name dialog makes a new profile with that score, and it takes the guest's place for "Sing again". The winner wears the crown in Players (on the picture) and Singing (before the name) until someone else wins or the app closes. A profile wears it in any slot. A guest has no identity, so it wears the crown only in the slot it won in, while that slot stays a guest; saving the guest to a profile carries the crown over. A song nobody wins leaves the crown where it is. The `sing` command doesn't carry it. With scoring off, "Thanks for singing!" and the names, without scores, stars or crown.

### Sound effects

Short sounds in the feel of a soft UI click, all CC0 from the Kaino library (`assets/sounds/README.md`), trimmed and levelled, and built into the program. They play on a stream of their own beside the song, on the "Output" device.

| When | Sound |
|---|---|
| Focus moves, a slider steps, a key is typed | soft tap, the quietest |
| Confirm, and X, Y and Menu where they do something, including Press Start and starting a song | button click |
| Back | menu back |
| A name that is taken, a mic test that can't run | not allowed |
| The song pauses (any reason) | record scratch |
| Resume | the scratch backwards, then a beep on 2 and on 1 |
| A star fills on the results | star collect, once per frame with a new star |
| The crown lands (or the results with scoring off) | applause, and a short fanfare with a personal best or song record |

A screen asks for its own sounds; otherwise presses get theirs (Confirm, Back, movement). Nothing plays while a song runs, as the mics would hear it: only the pause menu has sounds. Nor during "Test mics". The same sound again within 40 ms is left out, and up to eight play at once.

### Settings (`08`)

Changes apply at once. Each section has its own reset. Look and Video show a live preview: a small drawing of the singing screen with made-up notes and words, the selected song's cover standing in for its video or picture. Opened from the song list with Menu (F10); "Back to songs" or Menu closes it. B goes up a level: from a row or button to the section list, and from there to the songs. Left and Right change a slider, a choice or a list and never move focus out of it; lists (profiles, pictures, outputs) go round. A switch changes only with A, so Left there goes to the section list.

- A section with more rows than fit scrolls to keep the focused row in view.
- **Look:** theme, sparkles (full, subtle: a third of them, off), text and bar size (Large: lyrics, names and note bars 1.25 times, the theme's `large_scale`), syllables on notes
- **Video:** background, dimming, colours from the cover (on/off, for the visualiser), fullscreen (F11 anywhere), monitor. The monitor applies to fullscreen; a window is placed on it only where the desktop allows (X11, not Wayland)
- **Sound:** output (System, or a named one; an unplugged one stays on the list and plays on the system's), music, original singer, same loudness (on/off), preview on/off and volume, sound effects volume (default 70%, 0 is off)
- **Microphones:** the mics are open while this section shows, off ones too. First what is for all mics: "Test mics" (section 6), and, only when two mics have the same name, "Swap the two identical mics". Then a card per mic, in the order the system lists them (so a card doesn't move while you change it), with a stripe of its player colour, soft for a mic that is off: "P1 · " and its name, a level meter in the player's colour (-60 dB to 0 dB) with a mark for how loud a voice must be, and a sensitivity slider (60% is the pitch detector's -40 dB; each 20% more hears 10 dB quieter). Sensitivity is kept by mic name. Under it, **Player**: P1 to P4 or Off, kept by mic name. Choosing a player that another mic has gives that mic this one's old player; Off means never used (a laptop's own mic, a webcam's), even when plugged in later. A mic with no player chosen takes the first one free, in the order the system lists them. Under that, the mic's delay, 0–500 ms in 5 ms steps, default 120, with what the last "Test mics" found for it in place of the help ("Not tested yet" before).
- **Singing:** scoring, scroll speed, difficulty for guests. Scoring off: no live scores, nothing saved, and the results show "Thanks for singing!" with names only
- **Library and controls:** song folders (each with its song count and Remove), "Add a song folder" (opens the system's folder window, used with the mouse; SDL's folder dialog), "Look for new songs", controller symbols (Auto, Xbox, PlayStation, Nintendo, Steam, Wii), swap A and B, "Wii Remote pointer: Set up" (opens its setup screen, below), language (English, Deutsch: applies at once; its reset keeps the language). Changed folders are scanned again when the screen closes
- **Profiles:** settings rows rather than the design's chip list and editor card, so it works like every other section with a controller. Profile (Left and Right go through them; the help shows its stars: whole stars of its best on each song, gold for Hard, silver for Medium, bronze for Easy), Name (Rename: the name dialog), Picture (the 18 animals, then the files in `~/.local/share/karaoke-star/pictures/`; Left and Right step through them, and Confirm opens a grid of them all, six to a row, on the current one, with the focused one's name below: Confirm picks, Back leaves it as it was), difficulty, "Delete profile" (asks "Delete this profile and all its scores?", Cancel or Delete), "New profile", and "Your own pictures" (Open folder: shows the folder in the system's file browser with `xdg-open`, making it first). The chosen profile's picture is shown beside the rows. No reset.

All interface text is in `strings.rs`, in English; `strings::tr` gives the German (`strings/german.rs`, looked up by the English text) when German is chosen, and sentence-building functions check the language themselves. The developer screens (`widgets`, the results demo) stay English.

## 9. Library and search

- Default folder `~/Music/UltraStar`, more can be added: `karaoke-star add-folder <folder>`, in Settings, Library and controls, or `song_folders` in the settings file. A song is any folder with a UltraStar `.txt`. A song without an audio file is skipped with a warning.
- Cache parsed headers in the database with file size and time. On start show the cache at once, then look for changes in the background. A folder that can't be read (an unmounted drive) keeps its cached songs.
- **Song identity** is a 64-bit FNV-1a hash of the note lines only (voice, type, beat, length, pitch, syllable, line breaks), so scores survive renamed folders and corrected headers.

**Search** covers title, artist, year, genre, language, edition, tags and the word "duet". Split the query into words, and every word must appear. Show title matches first, then artist, then the rest. Ignore case, accents and apostrophes: "uber" finds "Über", "dont" finds "Don’t", and "ss" finds "ß".

**Other scripts:** also index a romanised form, so Latin letters find everything. `any_ascii` works for Cyrillic and kana and roughly for Korean. **It reads kanji as Chinese** ("夜の灯台" gives "YenoDengTai" instead of "yoru no todai"). So for Japanese titles with kanji, don't index its output. Use a reading from the file or folder name if it contains one, otherwise let the player enter it. A Japanese dictionary would be a large dependency.

Sort Japanese by reading, else by Unicode order. Use a CJK-capable font fallback.

## 10. Data

Follow the XDG folders: settings in `~/.config/karaoke-star/settings.toml`, database and avatars in `~/.local/share/karaoke-star/`, thumbnails in `~/.cache/karaoke-star/`.

```sql
profiles(id, name, avatar, difficulty, created_at)
performances(id, profile_id, song_hash, score, difficulty, voice, players,
             notes_hit, notes_total, golden_hit, golden_total,
             lines_perfect, lines_total, sung_at)
songs(hash, path, title, artist, ..., file_size, file_mtime)
song_overrides(song_hash, lyric_offset_ms)
beats(audio, file_size, file_mtime, beats, loudness, peak)
                       -- seconds, as f32, and LUFS (NULL: silent), found on scanning
```

Use `PRAGMA user_version` for migrations. Deleting a profile deletes its performances. Write a score before the results screen appears, so it can't get lost. Aborted songs are not saved, and neither are guests' scores or 0 points (a silent mic). `lineup(slot, seat)` keeps the last line-up; a built-in picture is stored as `builtin:<n>`, an own picture as `file:<path>`.

`settings.toml` has a section per settings page (`[look]`, `[video]`, `[sound]`, `[singing]`, `[controls]` with the language, `[mics]` with `swap`, `delay_ms` for mics without their own, and `[mics.sensitivity]` and `[mics.delay]` by mic name) next to `song_folders`. Every key has a default, so missing keys and older files load; dimming and syllables left out follow the theme. The file is written next to itself and renamed, by the store thread.

Profiles, scores and lyric timing are read once at start (by the library thread, before the songs) and kept in memory. Changes are sent to a store thread that writes them, so the main thread never waits on the disk; it finishes what was sent before the app closes. The database runs in WAL mode, as two threads open it.

## 11. Controllers

Screens receive actions. Symbols follow the controller used last, or show keyboard keys.

| Action | Keyboard | Xbox | PlayStation | Nintendo | Steam | Wii Remote |
|---|---|---|---|---|---|---|
| Confirm | Enter | A | ✕ | A (right) | A | A |
| Back | Esc | B | ○ | B (bottom) | B | B (trigger) |
| Search | `/` | X | □ | Y (left) | X | 1 |
| Random | F5 | Y | △ | X (top) | Y | 2 |
| Previous, next tab | Page Up, Down | LB RB | L1 R1 | L R | L1 R1 | − + |
| Previous, next letter | Ctrl + Page Up, Down | LT RT | L2 R2 | ZL ZR | L2 R2 | none |
| Pause, settings | F10 | ☰ | Options | + | ☰ | Home |

- Confirm and Back follow the **printed** letter, the other two follow the **position**. "Swap A and B" swaps Confirm and Back again, on every controller (not the keyboard).
- D-pad, arrow keys and left stick move. Holding repeats after 350 ms, then every 90 ms, on our own timing (the system's key repeat is ignored). A repeat is marked as one: a held move adjusts a control to its end and stops there; only a new press moves focus out of it.
- The stick and the triggers count as pressed past halfway and released below 35%, so one resting near the line doesn't press over and over. The longer stick axis wins.
- Focus moves to the nearest element in that direction: centre to centre, sideways distance costing 2.5 times as much as distance ahead, and only elements whose centre lies past the current one's edge. A settings row counts as one element, its whole width, so rows form a straight column. Each screen remembers its focus.
- Elements with a button of their own show it, as a key cap like the hint bar's: X on the search field while the keyboard is closed, B before "Clear", A on Sing, Y on Surprise me, B and Menu on the players screen's footer buttons, and X, B and Menu on the keyboards' Space, Delete and Done.
- PlayStation's ✕ ○ □ △, the Xbox and Steam ☰, the arrows and ⌫ are drawn as shapes in the cap's ink (sizes from the theme), as the fonts don't all have them; a cap with one symbol is round. So is the ♪ before the start screen's song.
- Every menu screen shows the available buttons in a hint bar. Symbols follow the controller used last, or keys after the keyboard; the "controller symbols" setting (Auto, Xbox, PlayStation, Nintendo, Steam, Wii) can fix them. Steam Deck and Steam Controller are known by name, and so are Wii controllers: SDL reports them as standard pads but puts A on the right, so the Wii Remote has symbols of its own and the Wii U Pro Controller is Nintendo. Other types come from SDL. A hint whose button the controller lacks (letters on a bare Wii Remote) is left out.
- The Wii Remote Plus has the Wii U Pro Controller's product number, so SDL gives it the Pro Controller's layout, where its D-pad does nothing. We add the first Wii Remote's layout for it, for the kernel's name "Nintendo Wii Remote" only (`crc:60be` in the mapping), so a real Pro Controller keeps its own.
- A controller SDL finds but has no button layout for can't be used. The log names it with its GUID ("controller not usable"), which is what a mapping for it needs.
- If Steam runs in the background, one controller may appear twice, or with the wrong type. The same action from another controller within 40 ms is ignored as a duplicate, and the symbol setting fixes a wrong type.
- `karaoke-star widgets` is a test screen laid out like the settings: every shared widget, a "Last button" line that names each press and its controller, and working Controls rows (symbols, swap A and B).

### Pointing: Wii Remotes and the mouse

Menus can also be used by pointing, with a Wii Remote and a sensor bar as on the Wii, or with a mouse. Buttons keep working as above; pointing is an extra, never needed.

- **Wii Remotes** are read through the Linux kernel's Wii driver, which shows each remote as several input devices next to its buttons: "Nintendo Wii Remote IR" (the camera's view of the bar's lights; opening it turns the camera on), "Nintendo Wii Remote Accelerometer" and "Nintendo Wii Remote Motion Plus" (the gyro, if the remote has one). A worker thread per device reads it as a file and sends readings to the main thread; with a remote connected, the main loop waits at most 15 ms for events, so its pointer appears at once. No new dependency, no `unsafe`. Linux only; on Windows only the mouse points.
- **Aiming** is pure and unit-tested. The bar's two lights give two dots in the camera's 1024x768 image (x right, y up: turning right moves them left, tilting up moves them down). Their midpoint, mirrored, is where the remote points; their angle, with the accelerometer to tell up from down, undoes twisting the remote. Aim is measured in bar widths (the distance between the dots), so it holds at any distance from the screen, and a straight-line map per axis (the calibration) turns it into a place in the window. Before any setup the window is taken as five bar widths wide with the bar below it. With Motion Plus, the gyro moves the pointer between camera readings and smooths it, and for up to 1 s after the dots go out of view; without it, light smoothing only. The gyro's zero is learned whenever the remote is still for 1 s (no axis moving more than 400 units); 0.12 camera pixels per unit and second, for turning and tilting alike, was measured on a Wii Remote Plus. No dots for longer: that remote's pointer hides. Up to 10% of the window past an edge it stays at the edge; further out it hides.
- **Scrolling:** a remote's pointer held in the band at the top or bottom of a long list (the song grid; a settings section whose rows don't all fit), 70 design units deep (theme), steps the focus a row up or down, and the list scrolls with it. It waits 0.35 s first, so passing through doesn't scroll; then a step every 0.4 s at the band's inner side down to every 0.07 s at the list's edge. Once scrolling, it carries on with the pointer up to a band's depth past the list's edge, and through gaps of up to 0.25 s out of the band, since a remote held near an edge trembles across it; it never starts out there, where there are buttons. It never leaves the list. While a pointer scrolls it highlights nothing. The mouse scrolls with its wheel instead.
- **Setup screen** (Settings › Library and controls › Wii Remote pointer › Set up): full window, without the neon frame. It shows what the camera sees, as dots in a picture of its view, and says whether the remote sees both of the bar's lights, one or none: that shows why a pointer falters near an edge. Then "Point at the target in the top left and press A", at 12% and 15% of the window, and the same in the bottom right at 88% and 85%. The two aims give the calibration, used at once and saved in the settings for all remotes. Aims that don't make sense (the same for both, or the wrong way round) are refused: "That didn't work", and A starts over. X starts over at any time; B goes back to the settings. The first remote that sees the bar is the one measured. The section's reset forgets the setup.
- **Cursors** are drawn by us, with sizes from the theme: a slim triangle with rounded corners on a dark edge, its tip at the point and leaning like an arrow; the system cursor is hidden over the window. Each remote's cursor has the player colour of its order of connection (first red, then blue, green, purple); the mouse's uses the theme's ink. Nothing points while singing; the pause menu does.
- **Hiding:** the mouse cursor shows when the mouse moves, and hides on a key or on a button of any controller that isn't a Wii Remote. A remote's cursor shows while it points at the screen; its own buttons don't hide it.
- **Using it:** each screen knows where its focusable elements are, as last drawn. A pointer moving onto one highlights it, as focus does (one resting, moving less than 0.4% of the window, doesn't take focus back from the buttons), but nothing is chosen by passing over it: a click does, and so does A on a Wii Remote while its pointer is on the window, at that pointer (each remote's A at its own). With its pointer off the window, a remote's A is Confirm as on any controller. The mouse: right click is Back, the wheel is Up and Down. A click on a song selects it, a second click sings it; on a choice it picks the option clicked, on a slider or stepper it steps towards the side clicked; anywhere on the start screen, or during the results' count, it is A. The mouse's clicks count as their own device, showing keyboard keys.
- **Rule 5:** a remote that disconnects, a bar that is off, or an IR device the user isn't allowed to open just means no pointer. The last is logged once; the README gives a udev rule. On Fedora the remote's devices are readable without one.

## 12. Budgets

Measure in a release build with 250 songs. Memory is the proportional set size (`Pss` in `/proc/<pid>/smaps_rollup`): shared libraries such as the GPU driver count only in part, since every program that loads them shares them.

| What | Limit |
|---|---|
| Binary | 20 MB, without fonts |
| Start to usable song list | 1 s with a warm cache |
| Memory in menus | 150 MB |
| Memory with 1080p video | 300 MB |
| Frame rate | Display rate without visible stutter. When nothing moves in a menu, don't redraw |
| Lyrics and notes against audio | Within 20 ms |
| Video against audio | Within 60 ms |

## 13. Milestones

The game was built in this order. Each milestone ended with something to try.

| # | Result | Done when |
|---|---|---|
| 0 | Project, SDL3 window, FFmpeg linked, GPU clears the screen | `cargo run` opens a window and Esc closes it |
| 1 | Parser and `check` command | All 250 songs parse or give a clear reason. Unit tests cover section 4 |
| 2 | Audio playback and clock | A song plays. The log shows a steady position. Pause and seek work |
| 3 | Singing screen without mic, Clean theme | Notes and lyrics run in time with a real song |
| 4 | Video background | Video stays in sync after pausing and seeking. All three background modes work |
| 5 | Microphones and live pitch | Two mics show two separate singers' blocks at the right height |
| 6 | Scoring, sparkles, results | Two people sing and get plausible scores, stars and a crown |
| 7 | Actions, focus, hint bar, shared widgets | A test screen works fully with each controller |
| 8 | Library, song picker, search, on-screen keyboard | Finding and starting any song takes only a controller |
| 9 | Profiles and player selection | Scores are saved and shown in the picker |
| 10a | Pause menu and settings: Look, Video, Sound, Singing, Library and controls | Everything in those sections and the pause menu can be changed and survives a restart |
| 10b | Settings: Microphones, Profiles (with "Save to a profile" on the results), German | Everything else in section 8 can be changed and survives a restart |
| 11 | Arcade theme, start screen, travelling crown, polish | Themes switch live. Budgets are met |
| 12 | Packaging | Installs with an icon and menu entry: Fedora, Arch, Debian, AppImage and Windows, built by GitHub Actions (section 2, Packaging) |
| 13 | Pointing: Wii Remote with sensor bar, and the mouse (section 11) | Every menu screen can be used by pointing, with a remote or a mouse |
| 14 | Visualiser for songs without a video (section 5) | It moves with the music in every theme, and notes and lyrics stay easy to read |

Milestones 2 to 4 carried the most risk, sync and video, so they came before the menus.

**Test song.** Generate it, don't download one: a script that writes a short `.txt` and matching sine-wave audio with clicks on each note. Include a duet version. It makes sync audible and gives scoring tests a "perfect singer" by feeding the tones into the pitch detector. Video is tested with your own songs instead of a generated one: `tests/video_real_file.rs` plays the file named by `KS_TEST_VIDEO`, and nothing from those songs goes into git.

## 14. Later

Keep the design open for these, but don't build them: phone queue by QR code, vocal separation as a separate tool that writes `#VOCALS` and `#INSTRUMENTAL` files, medley mode, full button remapping, playlists, romanised lyrics.

## 15. About the design files

- `design/screens/*.png`: what each screen should look like, at 1280x720.
- `design/source/*.html`: the mockups behind them, with exact positions, sizes and animation maths. They need their original editor to run, so read them as reference and don't port the code.
- `themes/*.toml`: the colours and sizes as a starting point for the real theme files.
- The mockups show placeholders for music videos, covers and avatars. Songs and names are invented.
- Where a mockup and this document differ, this document wins.
- The Jukebox theme's designs are `design/screens/*-jukebox.png`, with exact values in `design/source/*-jukebox.html`.
- Fonts: Figtree, Lilita One, Righteous and Monoton, all under the SIL Open Font License, are in `assets/fonts/` with their licence texts.
