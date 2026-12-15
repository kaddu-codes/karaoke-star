//! Decoding a song's video with FFmpeg into 8-bit YUV 4:2:0 planes.
//! SPEC section 5.
//!
//! A thin wrapper: open a file, decode the next frame, seek. Frames that are
//! already 4:2:0 and at most 1080p are copied as they are; anything else
//! (10-bit, 4:4:4, RGB, 4K) goes through FFmpeg's scaler first.

use std::path::Path;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::format::Pixel;
use ffmpeg_next::software::scaling;
use ffmpeg_next::util::color;
use ffmpeg_next::{Packet, frame, media};

use super::VideoError;
use crate::media::color::{Matrix, Range, yuv_to_rgb_rows};

/// SPEC section 5: cap the upload at 1080p.
const MAX_WIDTH: u32 = 1920;
const MAX_HEIGHT: u32 = 1080;
/// When the file doesn't say its frame rate.
const DEFAULT_FRAME_S: f64 = 1.0 / 25.0;

/// One picture, ready for the GPU.
pub struct VideoFrame {
    /// Different for every frame and picture made, so the GPU knows when to
    /// upload.
    pub id: u64,
    /// Which seek this frame belongs to; older ones are thrown away.
    pub generation: u64,
    /// Video time in seconds, from the start of the video.
    pub time_s: f64,
    pub width: u32,
    pub height: u32,
    /// Width over height as it should look on screen. Differs from
    /// `width / height` for videos with non-square pixels.
    pub aspect: f32,
    /// Brightness, `width` by `height`.
    pub y: Vec<u8>,
    /// Colour, half the size in both directions (rounded up).
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    /// For the shader: `rgb = row · (y, u, v) + bias`, see `media::color`.
    pub to_rgb: [[f32; 4]; 3],
}

impl VideoFrame {
    pub fn chroma_size(&self) -> (u32, u32) {
        chroma_size(self.width, self.height)
    }
}

fn chroma_size(width: u32, height: u32) -> (u32, u32) {
    (width.div_ceil(2), height.div_ceil(2))
}

/// What `next` produced.
pub enum Decoded {
    Frame(VideoFrame),
    /// A frame was decoded but was too late to keep.
    Dropped,
    End,
}

pub struct VideoDecoder {
    input: ffmpeg::format::context::Input,
    stream_index: usize,
    decoder: ffmpeg::decoder::Video,
    time_base_s: f64,
    start_time_s: f64,
    frame_s: f64,
    /// Made when a frame needs converting, kept while the input stays alike.
    scaler: Option<Scaler>,
    /// After a seek: drop frames that end before this video time.
    skip_until_s: Option<f64>,
    last_time_s: f64,
    end_of_file_sent: bool,
    decoded: frame::Video,
}

struct Scaler {
    context: scaling::Context,
    input: (Pixel, u32, u32),
    output: frame::Video,
}

impl VideoDecoder {
    pub fn open(path: &Path) -> Result<Self, VideoError> {
        let input = ffmpeg::format::input(path)
            .map_err(|e| VideoError::Other(format!("could not open {}: {e}", path.display())))?;
        // Music files often carry their cover as a one-frame "video": not a
        // video for us.
        let stream = input
            .streams()
            .filter(|s| s.parameters().medium() == media::Type::Video)
            .find(|s| {
                !s.disposition()
                    .contains(ffmpeg::format::stream::Disposition::ATTACHED_PIC)
            })
            .ok_or(VideoError::NoVideo)?;
        let stream_index = stream.index();
        let time_base = stream.time_base();
        let time_base_s = f64::from(time_base.numerator()) / f64::from(time_base.denominator());
        let start_time_s = match stream.start_time() {
            ffmpeg::ffi::AV_NOPTS_VALUE => 0.0,
            ticks => ticks as f64 * time_base_s,
        };
        let rate = stream.avg_frame_rate();
        let frame_s = if rate.numerator() > 0 && rate.denominator() > 0 {
            f64::from(rate.denominator()) / f64::from(rate.numerator())
        } else {
            DEFAULT_FRAME_S
        };

        let codec_id = stream.parameters().id();
        let mut context = ffmpeg::codec::context::Context::from_parameters(stream.parameters())
            .map_err(|e| VideoError::Other(format!("unreadable video stream: {e}")))?;
        // Let FFmpeg use every core; it picks the number.
        context.set_threading(ffmpeg::codec::threading::Config {
            kind: ffmpeg::codec::threading::Type::Frame,
            ..Default::default()
        });
        let decoder = match context.decoder().video() {
            Ok(decoder) => decoder,
            Err(ffmpeg::Error::DecoderNotFound) => {
                return Err(VideoError::MissingCodec(crate::media::codec_name(codec_id)));
            }
            Err(e) => {
                return Err(VideoError::Other(format!(
                    "could not start the decoder: {e}"
                )));
            }
        };

        Ok(VideoDecoder {
            input,
            stream_index,
            decoder,
            time_base_s,
            start_time_s,
            frame_s,
            scaler: None,
            skip_until_s: None,
            last_time_s: 0.0,
            end_of_file_sent: false,
            decoded: frame::Video::empty(),
        })
    }

    /// Jumps to a video time. The next frame returned is the one on screen
    /// at that time.
    pub fn seek(&mut self, video_s: f64) -> Result<(), VideoError> {
        let video_s = video_s.max(0.0);
        let target = ((video_s + self.start_time_s) * f64::from(ffmpeg::ffi::AV_TIME_BASE)) as i64;
        // Land on the key frame at or before the target, then decode up to it.
        self.input
            .seek(target, ..target)
            .map_err(|e| VideoError::Other(format!("seek failed: {e}")))?;
        self.decoder.flush();
        self.end_of_file_sent = false;
        self.skip_until_s = Some(video_s);
        Ok(())
    }

    /// Decodes the next frame. Frames that end before `late_before_s` are
    /// decoded (later frames need them) but not converted.
    pub fn next(&mut self, late_before_s: f64) -> Result<Decoded, VideoError> {
        loop {
            match self.decoder.receive_frame(&mut self.decoded) {
                Ok(()) => {
                    let time_s = self.frame_time_s();
                    self.last_time_s = time_s;
                    let drop_before = self.skip_until_s.unwrap_or(f64::MIN).max(late_before_s);
                    if time_s + self.frame_s <= drop_before {
                        return Ok(Decoded::Dropped);
                    }
                    self.skip_until_s = None;
                    return self.convert(time_s).map(Decoded::Frame);
                }
                Err(ffmpeg::Error::Eof) => return Ok(Decoded::End),
                Err(ffmpeg::Error::Other { errno })
                    if errno == ffmpeg::util::error::EAGAIN && self.end_of_file_sent =>
                {
                    return Ok(Decoded::End);
                }
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::util::error::EAGAIN => {
                    self.send_next_packet();
                }
                // A damaged frame: skip it, as players do.
                Err(ffmpeg::Error::InvalidData) => continue,
                Err(e) => return Err(VideoError::Other(format!("video decoding failed: {e}"))),
            }
        }
    }

    /// The decoded frame's time, from the start of the video.
    fn frame_time_s(&self) -> f64 {
        match self.decoded.timestamp() {
            Some(ticks) => ticks as f64 * self.time_base_s - self.start_time_s,
            // No timestamp at all: assume it follows the last one.
            None => self.last_time_s + self.frame_s,
        }
    }

    /// Feeds the decoder the next packet of our stream, or the end-of-file
    /// signal when there are none left.
    fn send_next_packet(&mut self) {
        let mut packet = Packet::empty();
        loop {
            match packet.read(&mut self.input) {
                Ok(()) if packet.stream() == self.stream_index => {
                    // A damaged packet is skipped, not fatal.
                    let _ = self.decoder.send_packet(&packet);
                    return;
                }
                Ok(()) => continue,
                Err(ffmpeg::Error::InvalidData) => continue,
                // The end, or a read error such as a cut-off file: show what
                // we have, then stop.
                Err(_) => {
                    self.end_of_file_sent = true;
                    let _ = self.decoder.send_eof();
                    return;
                }
            }
        }
    }

    /// Copies `self.decoded` into a `VideoFrame`, converting it first if it
    /// isn't 8-bit 4:2:0 at most 1080p.
    fn convert(&mut self, time_s: f64) -> Result<VideoFrame, VideoError> {
        let source = &self.decoded;
        let (width, height) = (source.width(), source.height());
        if width == 0 || height == 0 {
            return Err(VideoError::Other("the video has no picture size".into()));
        }
        let format = source.format();
        let aspect = display_aspect(width, height, source.aspect_ratio());
        let matrix = matrix_for(source.color_space(), height);
        // "J" formats are full range whatever the frame says.
        let j_format = matches!(format, Pixel::YUVJ420P | Pixel::YUVJ422P | Pixel::YUVJ444P);
        let full_range = j_format || source.color_range() == color::Range::JPEG;

        let fits = width <= MAX_WIDTH && height <= MAX_HEIGHT;
        let (frame, range, matrix) = if fits && matches!(format, Pixel::YUV420P | Pixel::YUVJ420P) {
            let range = if full_range {
                Range::Full
            } else {
                Range::Limited
            };
            (source, range, matrix)
        } else {
            let (out_w, out_h) = fit_within(width, height, MAX_WIDTH, MAX_HEIGHT);
            let needs_new = self
                .scaler
                .as_ref()
                .is_none_or(|s| s.input != (format, width, height) || s.output.width() != out_w);
            if needs_new {
                let context = scaling::Context::get(
                    format,
                    width,
                    height,
                    Pixel::YUV420P,
                    out_w,
                    out_h,
                    scaling::Flags::BILINEAR,
                )
                .map_err(|e| {
                    VideoError::Other(format!("can't convert {} video: {e}", pixel_name(format)))
                })?;
                self.scaler = Some(Scaler {
                    context,
                    input: (format, width, height),
                    output: frame::Video::new(Pixel::YUV420P, out_w, out_h),
                });
            }
            let Some(scaler) = self.scaler.as_mut() else {
                // Impossible: set just above.
                return Err(VideoError::Other("no scaler".into()));
            };
            scaler
                .context
                .run(&self.decoded, &mut scaler.output)
                .map_err(|e| VideoError::Other(format!("video conversion failed: {e}")))?;
            // The scaler turns "J" formats into limited range and RGB into
            // limited BT.601. Other formats pass through with their range.
            let (range, matrix) = if is_rgb(format) {
                (Range::Limited, Matrix::Bt601)
            } else if full_range && !j_format {
                (Range::Full, matrix)
            } else {
                (Range::Limited, matrix)
            };
            (&scaler.output, range, matrix)
        };

        let (w, h) = (frame.width(), frame.height());
        let (cw, ch) = chroma_size(w, h);
        Ok(VideoFrame {
            id: crate::media::next_id(),
            generation: 0,
            time_s,
            width: w,
            height: h,
            aspect,
            y: copy_plane(frame, 0, w, h),
            u: copy_plane(frame, 1, cw, ch),
            v: copy_plane(frame, 2, cw, ch),
            to_rgb: yuv_to_rgb_rows(matrix, range),
        })
    }
}

/// One plane without FFmpeg's row padding.
fn copy_plane(frame: &frame::Video, index: usize, width: u32, height: u32) -> Vec<u8> {
    let stride = frame.stride(index);
    let data = frame.data(index);
    let (width, height) = (width as usize, height as usize);
    let mut out = Vec::with_capacity(width * height);
    for row in 0..height {
        let start = row * stride;
        // A short plane would be FFmpeg's bug; pad with black rather than
        // crash.
        match data.get(start..start + width) {
            Some(line) => out.extend_from_slice(line),
            None => out.resize(out.len() + width, 0),
        }
    }
    out
}

fn matrix_for(space: color::Space, height: u32) -> Matrix {
    match space {
        color::Space::BT709 => Matrix::Bt709,
        color::Space::BT470BG | color::Space::SMPTE170M | color::Space::FCC => Matrix::Bt601,
        color::Space::BT2020NCL | color::Space::BT2020CL => Matrix::Bt2020,
        _ => Matrix::guess_from_height(height),
    }
}

fn pixel_name(format: Pixel) -> &'static str {
    format.descriptor().map_or("unknown", |d| d.name())
}

fn is_rgb(format: Pixel) -> bool {
    let name = pixel_name(format);
    ["rgb", "bgr", "gbr", "pal8"]
        .iter()
        .any(|k| name.contains(k))
}

/// Width over height on screen, from the size and the pixel shape.
fn display_aspect(width: u32, height: u32, pixel: ffmpeg::Rational) -> f32 {
    let square = width as f32 / height.max(1) as f32;
    if pixel.numerator() > 0 && pixel.denominator() > 0 {
        square * pixel.numerator() as f32 / pixel.denominator() as f32
    } else {
        square
    }
}

/// The largest even size within `max_w` by `max_h` with the same shape.
fn fit_within(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let scale = (max_w as f64 / width as f64)
        .min(max_h as f64 / height as f64)
        .min(1.0);
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
    (even(width as f64 * scale), even(height as f64 * scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_at_1080p_keeping_the_shape() {
        assert_eq!(fit_within(3840, 2160, 1920, 1080), (1920, 1080));
        assert_eq!(fit_within(1280, 720, 1920, 1080), (1280, 720));
        assert_eq!(fit_within(4096, 1716, 1920, 1080), (1920, 804));
        // Odd sizes become even, which 4:2:0 needs.
        assert_eq!(fit_within(853, 481, 1920, 1080), (854, 482));
    }

    #[test]
    fn chroma_rounds_up() {
        assert_eq!(chroma_size(640, 360), (320, 180));
        assert_eq!(chroma_size(853, 481), (427, 241));
    }

    #[test]
    fn non_square_pixels() {
        // A 720x576 PAL DVD with 16:15 pixels shows as 4:3.
        let aspect = display_aspect(720, 576, ffmpeg::Rational(16, 15));
        assert!((aspect - 4.0 / 3.0).abs() < 1e-3);
        let aspect = display_aspect(1280, 720, ffmpeg::Rational(0, 1));
        assert!((aspect - 16.0 / 9.0).abs() < 1e-6);
    }
}
