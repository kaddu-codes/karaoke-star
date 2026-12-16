//! Plays sound effects on their own output stream, beside a song's. The
//! sounds are made once (`sound::samples`) and handed to the audio
//! callback with it; the main thread then only sends "play sound n at this
//! loudness" through a lock-free ring. The callback mixes up to `VOICES`
//! sounds at once: rule 3, no allocation, locks, logs or I/O.

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use rtrb::{Consumer, Producer, RingBuffer};
use sdl3::AudioSubsystem;
use sdl3::audio::{
    AudioCallback, AudioDevice, AudioFormat, AudioSpec, AudioStream, AudioStreamWithCallback,
};

use crate::media::audio::{OUTPUT_CHANNELS, OUTPUT_RATE};
use crate::sound::{self, Cue};

/// Sounds playing at once; one more replaces the oldest.
const VOICES: usize = 8;
/// Plays asked for and not yet started.
const QUEUED: usize = 32;
const SCRATCH_SAMPLES: usize = 4096;
/// The same sound again this soon is left out: a held stick repeats
/// faster than a click should.
const AGAIN_AFTER: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, Copy)]
struct Play {
    sound: usize,
    gain: f32,
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    sound: usize,
    at: usize,
    gain: f32,
}

/// The callback's side: every sound, and what is playing.
struct Mixer {
    sounds: Vec<Box<[f32]>>,
    voices: [Option<Voice>; VOICES],
    plays: Consumer<Play>,
    scratch: Box<[f32]>,
}

impl Mixer {
    /// Mixes into interleaved output, overwriting it.
    fn fill(&mut self, out: &mut [f32]) {
        while let Ok(play) = self.plays.pop() {
            let free = self.voices.iter().position(Option::is_none);
            // All busy: the one furthest along gives way.
            let slot = free.unwrap_or_else(|| {
                (0..VOICES)
                    .max_by_key(|&i| self.voices[i].map_or(0, |v| v.at))
                    .unwrap_or(0)
            });
            self.voices[slot] = Some(Voice {
                sound: play.sound,
                at: 0,
                gain: play.gain,
            });
        }
        out.fill(0.0);
        for slot in &mut self.voices {
            let Some(voice) = slot else { continue };
            let Some(samples) = self.sounds.get(voice.sound) else {
                *slot = None;
                continue;
            };
            for frame in out.as_chunks_mut::<OUTPUT_CHANNELS>().0 {
                let Some(&s) = samples.get(voice.at) else {
                    break;
                };
                for channel in frame {
                    *channel += s * voice.gain;
                }
                voice.at += 1;
            }
            if voice.at >= samples.len() {
                *slot = None;
            }
        }
    }
}

impl AudioCallback<f32> for Mixer {
    fn callback(&mut self, stream: &mut AudioStream, requested: i32) {
        let mut remaining = usize::try_from(requested).unwrap_or(0);
        remaining -= remaining % OUTPUT_CHANNELS;
        let mut scratch = std::mem::take(&mut self.scratch);
        while remaining > 0 {
            let count = remaining.min(scratch.len());
            let piece = &mut scratch[..count];
            self.fill(piece);
            // Nothing useful to do if SDL can't take it (no logging here).
            let _ = stream.put_data_f32(piece);
            remaining -= count;
        }
        self.scratch = scratch;
    }
}

/// Sound effects, ready to play. Dropping it closes their stream.
pub struct Effects {
    plays: Producer<Play>,
    last: [Option<Instant>; sound::ALL.len()],
    output: Option<String>,
    // Field order matters: the stream must close before the device.
    _stream: AudioStreamWithCallback<Mixer>,
    _device: AudioDevice,
}

impl Effects {
    /// Opens a stream on the output named `output` (the "Output" setting),
    /// or the system's.
    pub fn open(audio: &AudioSubsystem, output: Option<&str>) -> Result<Effects> {
        let spec = AudioSpec {
            freq: Some(OUTPUT_RATE as i32),
            channels: Some(OUTPUT_CHANNELS as i32),
            format: Some(AudioFormat::f32_sys()),
        };
        let chosen = output.and_then(|name| {
            audio
                .audio_playback_device_ids()
                .ok()?
                .into_iter()
                .find(|id| id.name().is_ok_and(|n| n == name))
        });
        let device = AudioDevice::open_playback(audio, chosen.as_ref(), &spec)
            .map_err(|e| anyhow!("could not open the sound output for effects: {e}"))?;
        let (plays, consumer) = RingBuffer::new(QUEUED);
        let mixer = Mixer {
            sounds: sound::ALL
                .iter()
                .map(|cue| sound::samples(*cue).into_boxed_slice())
                .collect(),
            voices: [None; VOICES],
            plays: consumer,
            scratch: vec![0.0; SCRATCH_SAMPLES].into_boxed_slice(),
        };
        let stream = device
            .open_playback_stream_with_callback(&spec, mixer)
            .map_err(|e| anyhow!("could not start the sound effects: {e}"))?;
        stream
            .resume()
            .map_err(|e| anyhow!("could not start the sound effects: {e}"))?;
        Ok(Effects {
            plays,
            last: [None; sound::ALL.len()],
            output: output.map(str::to_owned),
            _stream: stream,
            _device: device,
        })
    }

    /// The output it plays on, as asked for.
    pub fn output(&self) -> Option<&str> {
        self.output.as_deref()
    }

    /// Plays `cue` at `gain` (0 to 1), unless the same played just now.
    pub fn play(&mut self, cue: Cue, gain: f32) {
        if gain <= 0.0 {
            return;
        }
        let now = Instant::now();
        let last = &mut self.last[cue.index()];
        if last.is_some_and(|at| now - at < AGAIN_AFTER) {
            return;
        }
        *last = Some(now);
        let _ = self.plays.push(Play {
            sound: cue.index(),
            gain,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixer() -> (Mixer, Producer<Play>) {
        let (plays, consumer) = RingBuffer::new(QUEUED);
        let mixer = Mixer {
            sounds: vec![
                vec![0.5; 3].into_boxed_slice(),
                vec![0.25; 10].into_boxed_slice(),
            ],
            voices: [None; VOICES],
            plays: consumer,
            scratch: vec![0.0; 16].into_boxed_slice(),
        };
        (mixer, plays)
    }

    #[test]
    fn sounds_mix_to_both_channels_and_end() {
        let (mut m, mut plays) = mixer();
        let _ = plays.push(Play {
            sound: 0,
            gain: 1.0,
        });
        let _ = plays.push(Play {
            sound: 1,
            gain: 0.5,
        });
        let mut out = [9.0; 8];
        m.fill(&mut out);
        // Three frames of both, then the second alone.
        assert_eq!(
            out,
            [0.625, 0.625, 0.625, 0.625, 0.625, 0.625, 0.125, 0.125]
        );
        let mut out = [9.0; 20];
        m.fill(&mut out);
        assert_eq!(out[..12], [0.125; 12]);
        assert_eq!(out[12..], [0.0; 8]);
        assert!(m.voices.iter().all(Option::is_none));
    }

    #[test]
    fn a_ninth_sound_replaces_the_oldest() {
        let (mut m, mut plays) = mixer();
        for _ in 0..VOICES {
            let _ = plays.push(Play {
                sound: 1,
                gain: 1.0,
            });
            m.fill(&mut [0.0; 2]);
        }
        let _ = plays.push(Play {
            sound: 0,
            gain: 1.0,
        });
        m.fill(&mut [0.0; 2]);
        assert!(m.voices.iter().all(Option::is_some));
        assert_eq!(
            m.voices
                .iter()
                .filter(|v| v.is_some_and(|v| v.sound == 0))
                .count(),
            1
        );
    }
}
