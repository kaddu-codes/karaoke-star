//! Cover thumbnails: 256 px squares, made on a worker thread (rule 4) and
//! cached on disk in `~/.cache/karaoke-star/thumbs/` (SPEC section 8).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use image::imageops::FilterType;
use tracing::{debug, warn};

/// Width and height of every thumbnail, in pixels.
pub const THUMB_SIZE: u32 = 256;
const JPEG_QUALITY: u8 = 88;

/// Something drawn from the cover texture: a song's cover or a profile
/// picture.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Picture {
    Cover(PathBuf),
    /// A built-in picture, `avatars::render`.
    Avatar(usize),
    Guest,
    /// The app's mark, for the start screen.
    Logo,
}

/// The mark without its background, 256 by 256 RGBA with straight alpha,
/// made from `assets/logo/mark.svg` (see `assets/logo/README.md`).
pub const LOGO: &[u8] = include_bytes!("../../assets/logo/mark-256.rgba");
/// The full app icon in the same format: the window's icon.
pub const ICON: &[u8] = include_bytes!("../../assets/logo/icon-256.rgba");

impl Picture {
    /// A profile's picture: own files are made into thumbnails like covers.
    pub fn of(avatar: &crate::store::records::Avatar) -> Picture {
        match avatar {
            crate::store::records::Avatar::Builtin(n) => Picture::Avatar(*n),
            crate::store::records::Avatar::File(path) => Picture::Cover(path.clone()),
        }
    }
}

/// A finished thumbnail: `THUMB_SIZE` squared RGBA pixels, or `None` when
/// the cover can't be read (the list then draws a placeholder).
pub struct Thumb {
    pub picture: Picture,
    pub pixels: Option<Vec<u8>>,
}

pub struct Thumbs {
    requests: Sender<Picture>,
    done: Receiver<Thumb>,
}

impl Thumbs {
    /// `cache`: the folder for thumbnail files, or `None` to keep none.
    pub fn new(cache: Option<PathBuf>) -> Thumbs {
        let (requests, wanted) = channel::<Picture>();
        let (finished, done) = channel();
        let spawned = std::thread::Builder::new()
            .name("thumbnails".into())
            .spawn(move || {
                let folder = cache.map(|c| c.join("thumbs"));
                if let Some(folder) = &folder {
                    let _ = std::fs::create_dir_all(folder);
                }
                for picture in wanted {
                    let pixels = match &picture {
                        Picture::Cover(cover) => thumbnail(cover, folder.as_deref()),
                        Picture::Avatar(n) => Some(crate::avatars::render(*n)),
                        Picture::Guest => Some(crate::avatars::render_guest()),
                        Picture::Logo => Some(LOGO.to_vec()),
                    };
                    if finished.send(Thumb { picture, pixels }).is_err() {
                        return;
                    }
                }
            });
        if let Err(error) = spawned {
            warn!("could not start the thumbnail thread: {error}");
        }
        Thumbs { requests, done }
    }

    /// Asks for a picture. It arrives through `finished`.
    pub fn request(&self, picture: &Picture) {
        let _ = self.requests.send(picture.clone());
    }

    /// Thumbnails done since the last call.
    pub fn finished(&self) -> Vec<Thumb> {
        let mut out = Vec::new();
        loop {
            match self.done.try_recv() {
                Ok(thumb) => out.push(thumb),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return out,
            }
        }
    }
}

/// From the disk cache if there, else made from the cover and saved.
fn thumbnail(cover: &Path, cache: Option<&Path>) -> Option<Vec<u8>> {
    let cached = cache.and_then(|folder| Some(folder.join(cache_name(cover)?)));
    if let Some(file) = &cached
        && let Ok(image) = image::open(file)
    {
        let image = image.to_rgba8();
        if image.width() == THUMB_SIZE && image.height() == THUMB_SIZE {
            return Some(image.into_raw());
        }
    }
    let image = match image::open(cover) {
        Ok(image) => image,
        Err(error) => {
            warn!("cover {} can't be read: {error}", cover.display());
            return None;
        }
    };
    // The middle square, as the grid shows covers square.
    let side = image.width().min(image.height());
    let square = image.crop_imm(
        (image.width() - side) / 2,
        (image.height() - side) / 2,
        side,
        side,
    );
    let small = square.resize_exact(THUMB_SIZE, THUMB_SIZE, FilterType::CatmullRom);
    if let Some(file) = &cached {
        let rgb = small.to_rgb8();
        let saved = std::fs::File::create(file)
            .map_err(|e| e.to_string())
            .and_then(|f| {
                let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                    std::io::BufWriter::new(f),
                    JPEG_QUALITY,
                );
                encoder.encode_image(&rgb).map_err(|e| e.to_string())
            });
        match saved {
            Ok(()) => debug!("thumbnail for {}", cover.display()),
            Err(error) => warn!("could not cache a thumbnail: {error}"),
        }
    }
    Some(small.to_rgba8().into_raw())
}

/// A file name that changes when the cover does: its path, size and time.
fn cache_name(cover: &Path) -> Option<String> {
    let meta = std::fs::metadata(cover).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    let key = format!("{}\n{}\n{mtime}", cover.display(), meta.len());
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Some(format!("{hash:016x}.jpg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_cover_becomes_a_cached_square() {
        let dir = std::env::temp_dir().join(format!("karaoke-star-thumbs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let cover = dir.join("cover.png");
        let picture = image::RgbaImage::from_fn(600, 300, |x, _| {
            if x < 150 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 255, 255])
            }
        });
        picture.save(&cover).expect("save cover");
        let pixels = thumbnail(&cover, Some(&dir)).expect("made");
        assert_eq!(pixels.len(), (THUMB_SIZE * THUMB_SIZE * 4) as usize);
        // The middle of a wide cover: blue, the red edge is cut off.
        assert!(pixels[2] > 200 && pixels[0] < 50, "{:?}", &pixels[..4]);
        let name = cache_name(&cover).expect("name");
        assert!(dir.join(&name).exists());
        // A second time comes from the cache.
        assert!(thumbnail(&cover, Some(&dir)).is_some());
        assert!(thumbnail(&dir.join("missing.jpg"), Some(&dir)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
