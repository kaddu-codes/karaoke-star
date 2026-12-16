# Sound effects

All from the Kaino Free SFX Library, https://kaino.dev/library/sfx, which
dedicates its sounds to the public domain (CC0 1.0 Universal; no credit
needed). Each `.s16` file is 48 kHz mono, signed 16-bit little-endian
samples, trimmed, faded out and levelled; `src/sound.rs` builds them into
the program. The record scratch also plays backwards for resuming.

| File | Kaino sound (id) | Part used | Used for |
|---|---|---|---|
| `move.s16` | Soft Tap 1 (`ui-click-soft-01`) | all | focus moves, sliders, typing |
| `confirm.s16` | Button Click 2 (`ui-click-02`) | all | Confirm, including Press Start and starting a song |
| `back.s16` | Menu Back 1 (`ui-back-01`) | first 0.26 s | Back |
| `cant.s16` | Action Not Allowed 1 (`ui-cant-do-01`) | first 0.34 s | a name taken, a failed test |
| `scratch.s16` | Record Scratch 1 (`trans-scratch-01`) | first 0.42 s | pause; backwards: resume |
| `countdown.s16` | Countdown Beep 1 (`ui-countdown-01`) | first beep, 0.21 s | 2 and 1 before resuming |
| `star.s16` | Star Collect 1 (`cas-star-collect-01`) | first 0.8 s | a star filling on the results |
| `best.s16` | Achievement Unlocked 1 (`ui-achievement-01`) | first 2.2 s | a personal best or song record |
| `applause.s16` | Applause 1 (`spt-applause-01`) | all | the crown landing |

To change one, download the WAV
(`https://kaino.dev/api/library/sfx/<id>/download?format=wav`), then cut it
with a fade-out and level it, for example to an RMS of -21 dBFS over its
loud part with peaks below -1 dBFS:

```
ffmpeg -ss 0 -t 0.26 -i ui-back-01.wav \
  -af "afade=t=in:d=0.003,afade=t=out:st=0.14:d=0.12,volume=-14.2dB" \
  -f s16le -ac 1 -ar 48000 back.s16
```

Loudness targets used (RMS of the loud part): move -27 dBFS; confirm -21;
back, cant, countdown, star, applause -22; scratch -19; best -20.
Moves are quietest because they come most often.
