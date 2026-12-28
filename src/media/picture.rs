//! Background pictures: the song's `#BACKGROUND`, or its cover blurred.
//! SPEC section 5, "Background modes".
//!
//! Loading happens on a worker thread (rule 4). The result is plain RGBA,
//! at most 1920x1080, ready for the GPU.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use anyhow::{Context, Result};
use image::DynamicImage;
use image::imageops::FilterType;

use crate::palette::{self, Palette};

/// Same cap as video: SPEC section 5.
const MAX_WIDTH: u32 = 1920;
const MAX_HEIGHT: u32 = 1080;
/// A blurred cover is made this small first: blurring is then quick, and
/// the GPU's smooth scaling can't show any blockiness through the blur.
const BLURRED_WIDTH: u32 = 256;
/// Enough of a cover to find its colours.
const COLORS_SIZE: u32 = 96;
/// Blur radii are given at the 1280-wide design size.
const DESIGN_WIDTH: f32 = 1280.0;

pub struct Picture {
    /// Different for every picture and frame made, so the GPU knows when to
    /// upload.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    /// Four bytes per pixel, rows top to bottom.
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn aspect(&self) -> f32 {
        self.width as f32 / self.height.max(1) as f32
    }
}

/// How to show the image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Look {
    Sharp,
    /// Blurred by this radius in design pixels, as the cover fills the
    /// window's width.
    Blurred(f32),
}

/// Opens an image. The file's real format wins over its extension, since
/// covers named `.jpg` are often PNGs.
fn open(path: &Path) -> Result<DynamicImage> {
    image::ImageReader::open(path)
        .with_context(|| format!("could not open {}", path.display()))?
        .with_guessed_format()
        .with_context(|| format!("could not read {}", path.display()))?
        .decode()
        .with_context(|| format!("{} is not a picture we can read", path.display()))
}

/// Loads a picture.
pub fn load(path: &Path, look: Look) -> Result<Picture> {
    let image = open(path)?;
    let image = match look {
        Look::Sharp if image.width() > MAX_WIDTH || image.height() > MAX_HEIGHT => {
            image.resize(MAX_WIDTH, MAX_HEIGHT, FilterType::Triangle)
        }
        Look::Sharp => image,
        Look::Blurred(radius) => {
            let small = image.resize(BLURRED_WIDTH, u32::MAX, FilterType::Triangle);
            let sigma = radius * small.width() as f32 / DESIGN_WIDTH;
            small.fast_blur(sigma)
        }
    };
    let rgba = image.into_rgba8();
    Ok(Picture {
        id: super::next_id(),
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Loads a picture on a worker thread. The answer arrives on the receiver.
pub fn load_in_background(path: PathBuf, look: Look) -> Receiver<Result<Picture>> {
    in_background(move || load(&path, look))
}

/// The colours of a cover (`palette::of_cover`), found on a worker thread.
pub fn colors_in_background(path: PathBuf) -> Receiver<Result<Option<Palette>>> {
    in_background(move || {
        let small = open(&path)?.thumbnail(COLORS_SIZE, COLORS_SIZE);
        Ok(palette::of_cover(&small.into_rgba8()))
    })
}

fn in_background<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Receiver<Result<T>> {
    let (sender, receiver) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("picture loader".into())
        .spawn(move || {
            let _ = sender.send(job());
        });
    if let Err(error) = spawned {
        // The sender went with the closure; make a new pair to report it.
        let (sender, receiver) = mpsc::channel();
        let _ = sender.send(Err(error).context("could not start the picture loader"));
        return receiver;
    }
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(path: &Path, width: u32, height: u32) {
        let image = image::RgbImage::from_fn(width, height, |x, _| {
            image::Rgb([if x % 2 == 0 { 255 } else { 0 }, 0, 0])
        });
        image.save(path).expect("test image saves");
    }

    #[test]
    fn large_pictures_are_capped() {
        let dir = std::env::temp_dir().join(format!("ks-picture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("big.png");
        write_png(&path, 3840, 2160);
        let picture = load(&path, Look::Sharp).expect("loads");
        assert_eq!((picture.width, picture.height), (1920, 1080));
        assert_eq!(picture.rgba.len(), 1920 * 1080 * 4);

        let blurred = load(&path, Look::Blurred(46.0)).expect("loads");
        assert_eq!(blurred.width, BLURRED_WIDTH);
        // Stripes one pixel wide blur into an even red.
        let reds: Vec<u8> = blurred.rgba.chunks(4).map(|p| p[0]).collect();
        let spread = reds.iter().max().unwrap_or(&0) - reds.iter().min().unwrap_or(&0);
        assert!(spread < 40, "spread {spread}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_misnamed_png_still_loads() {
        let dir = std::env::temp_dir().join(format!("ks-misnamed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let png = dir.join("real.png");
        write_png(&png, 8, 8);
        let jpg = dir.join("cover.jpg");
        std::fs::rename(&png, &jpg).expect("rename");
        assert!(load(&jpg, Look::Sharp).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn broken_files_are_errors_not_crashes() {
        let dir = std::env::temp_dir().join(format!("ks-broken-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("cover.jpg");
        std::fs::write(&path, b"not a picture").expect("write");
        assert!(load(&path, Look::Sharp).is_err());
        assert!(load(&dir.join("missing.jpg"), Look::Sharp).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
