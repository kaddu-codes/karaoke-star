//! Decoding a song's audio with FFmpeg into 48 kHz stereo float samples.
//! SPEC section 5.
//!
//! A thin wrapper: open a file, read the next block of samples, seek. Any file
//! FFmpeg can read works, including the sound of a music video.

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use ffmpeg_next as ffmpeg;
use ffmpeg_next::format::Sample;
use ffmpeg_next::format::sample::Type as SampleType;
use ffmpeg_next::software::resampling;
use ffmpeg_next::{ChannelLayout, Packet, frame, media};

/// The mixer's format: 48 kHz, two channels, interleaved `f32`.
pub const OUTPUT_RATE: u32 = 48_000;
pub const OUTPUT_CHANNELS: usize = 2;

pub struct AudioDecoder {
    input: ffmpeg::format::context::Input,
    stream_index: usize,
    decoder: ffmpeg::decoder::Audio,
    /// Made from the first decoded frame, and again if the format changes.
    resampler: Option<Resampler>,
    /// Seconds per tick of the stream's timestamps.
    time_base_s: f64,
    /// The stream's first timestamp. Song time 0 is the first sample.
    start_time_s: f64,
    duration_s: Option<f64>,
    /// After a seek: drop decoded samples before this song time.
    skip_until_s: Option<f64>,
    end_of_file_sent: bool,
    decoded: frame::Audio,
}

struct Resampler {
    context: resampling::Context,
    input_format: Sample,
    input_rate: u32,
    input_channels: u16,
    output_layout: ChannelLayout,
    /// 1 for mono songs, else 2.
    output_channels: usize,
    output: frame::Audio,
    /// How many frames `output` has room for.
    capacity: usize,
}

impl AudioDecoder {
    pub fn open(path: &Path) -> Result<Self> {
        let input = ffmpeg::format::input(path)
            .with_context(|| format!("could not open {}", path.display()))?;
        let stream = input
            .streams()
            .best(media::Type::Audio)
            .ok_or_else(|| anyhow!("{} has no audio", path.display()))?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let time_base_s = f64::from(time_base.numerator()) / f64::from(time_base.denominator());
        let start_time_s = match stream.start_time() {
            ffmpeg::ffi::AV_NOPTS_VALUE => 0.0,
            ticks => ticks as f64 * time_base_s,
        };
        let duration_s = match stream.duration() {
            ticks if ticks > 0 => Some(ticks as f64 * time_base_s),
            _ => match input.duration() {
                micros if micros > 0 => Some(micros as f64 / 1_000_000.0),
                _ => None,
            },
        };

        let codec = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
        let decoder = codec.decoder().audio().with_context(|| {
            format!(
                "FFmpeg can't decode the audio in {}. RPM Fusion's FFmpeg may have the codec",
                path.display()
            )
        })?;

        Ok(AudioDecoder {
            input,
            stream_index,
            decoder,
            resampler: None,
            time_base_s,
            start_time_s,
            duration_s,
            skip_until_s: None,
            end_of_file_sent: false,
            decoded: frame::Audio::empty(),
        })
    }

    pub fn duration_s(&self) -> Option<f64> {
        self.duration_s
    }

    /// Jumps to a song time. The next `read` starts exactly there.
    pub fn seek(&mut self, song_s: f64) -> Result<()> {
        let song_s = song_s.max(0.0);
        let target = ((song_s + self.start_time_s) * f64::from(ffmpeg::ffi::AV_TIME_BASE)) as i64;
        // Land on or before the target, then drop the samples before it.
        self.input.seek(target, ..target).context("seek failed")?;
        self.decoder.flush();
        self.resampler = None;
        self.end_of_file_sent = false;
        self.skip_until_s = Some(song_s);
        Ok(())
    }

    /// Appends the next block of samples to `out`. Returns `false` at the end
    /// of the file.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool> {
        loop {
            match self.decoder.receive_frame(&mut self.decoded) {
                Ok(()) => {
                    let before = out.len();
                    self.convert(out)?;
                    if out.len() > before {
                        return Ok(true);
                    }
                }
                Err(ffmpeg::Error::Eof) => return Ok(false),
                // Wants more input, but there is none: done.
                Err(ffmpeg::Error::Other { errno })
                    if errno == ffmpeg::util::error::EAGAIN && self.end_of_file_sent =>
                {
                    return Ok(false);
                }
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    self.send_next_packet()?;
                }
                Err(error) => return Err(error).context("audio decoding failed"),
            }
        }
    }

    /// Feeds the decoder the next packet of our stream, or the end-of-file
    /// signal when there are none left.
    fn send_next_packet(&mut self) -> Result<()> {
        let mut packet = Packet::empty();
        loop {
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.stream_index => {
                    // A damaged packet is skipped, not fatal.
                    let _ = self.decoder.send_packet(&packet);
                    return Ok(());
                }
                Ok(()) => continue,
                Err(ffmpeg::Error::InvalidData) => continue,
                // The end, or a read error such as a cut-off file: play what
                // we have, then stop.
                Err(_) => {
                    self.end_of_file_sent = true;
                    let _ = self.decoder.send_eof();
                    return Ok(());
                }
            }
        }
    }

    /// Resamples `self.decoded` to 48 kHz stereo and appends it to `out`,
    /// dropping anything before a seek target.
    fn convert(&mut self, out: &mut Vec<f32>) -> Result<()> {
        // Some files (WAV, for one) leave the channel layout unspecified.
        // Give the frame the usual layout, the same the resampler is set up
        // with, or it refuses the frame as "changed".
        if self.decoded.channel_layout().is_empty() {
            let layout = ChannelLayout::default(i32::from(self.decoded.channels()));
            self.decoded.set_channel_layout(layout);
        }
        let frame = &self.decoded;
        let needs_new = self.resampler.as_ref().is_none_or(|r| {
            r.input_format != frame.format()
                || r.input_rate != frame.rate()
                || r.input_channels != frame.channels()
        });
        if needs_new {
            self.resampler = Some(Resampler::new(frame)?);
        }
        let Some(resampler) = self.resampler.as_mut() else {
            return Ok(()); // Impossible: set just above.
        };

        // Room for this frame at the new rate, plus what the resampler holds.
        let needed = frame.samples() * OUTPUT_RATE as usize / frame.rate().max(1) as usize + 256;
        if needed > resampler.capacity {
            resampler.output = frame::Audio::new(
                Sample::F32(SampleType::Packed),
                needed,
                resampler.output_layout,
            );
            resampler.capacity = needed;
        }
        resampler.output.set_samples(resampler.capacity);
        resampler
            .context
            .run(frame, &mut resampler.output)
            .context("audio resampling failed")?;

        // After a seek, drop the frames before the target.
        let produced = resampler.output.samples();
        let mut drop_frames = 0;
        if let Some(target) = self.skip_until_s {
            // Without a timestamp we can't be precise, so start here.
            if let Some(pts) = frame.timestamp() {
                let frame_start = pts as f64 * self.time_base_s - self.start_time_s;
                let before = ((target - frame_start) * f64::from(OUTPUT_RATE)).round();
                if before >= produced as f64 {
                    return Ok(()); // All before the target.
                }
                drop_frames = before.max(0.0) as usize;
            }
            self.skip_until_s = None;
        }

        // Interleaved stereo out. Mono goes to both channels at full level.
        let channels = resampler.output_channels;
        let bytes = &resampler.output.data(0)[..produced * channels * 4];
        let values = bytes.as_chunks::<4>().0;
        for frame_values in values.chunks_exact(channels).skip(drop_frames) {
            let left = f32::from_ne_bytes(frame_values[0]);
            let right = frame_values.get(1).map_or(left, |v| f32::from_ne_bytes(*v));
            out.push(left);
            out.push(right);
        }
        Ok(())
    }
}

impl Resampler {
    fn new(frame: &frame::Audio) -> Result<Self> {
        // FFmpeg would turn mono into stereo 3 dB quieter. Keep mono as mono
        // here; `convert` copies it to both channels at full level.
        let (output_layout, output_channels) = if frame.channels() == 1 {
            (ChannelLayout::MONO, 1)
        } else {
            (ChannelLayout::STEREO, OUTPUT_CHANNELS)
        };
        let context = resampling::Context::get(
            frame.format(),
            frame.channel_layout(),
            frame.rate(),
            Sample::F32(SampleType::Packed),
            output_layout,
            OUTPUT_RATE,
        )
        .context("could not set up audio resampling")?;
        Ok(Resampler {
            context,
            input_format: frame.format(),
            input_rate: frame.rate(),
            input_channels: frame.channels(),
            output_layout,
            output_channels,
            output: frame::Audio::empty(),
            capacity: 0,
        })
    }
}
