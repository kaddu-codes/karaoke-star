//! Which covers are on the GPU: a few dozen slots, given to the covers on
//! screen and taken back from those that left it longest ago (SPEC section
//! 8: only visible covers are in GPU memory).

use std::collections::{HashMap, HashSet};

use crate::gpu::draw::{COVER_SLOTS, CoverUpload};
use crate::library::thumbs::{Picture, Thumbs};

pub struct Covers {
    thumbs: Thumbs,
    /// Which cover each slot holds and the frame it was last drawn in.
    slots: Vec<Option<(Picture, u64)>>,
    frame: u64,
    /// Asked for and not back yet.
    asked: HashSet<Picture>,
    /// Back from the thumbnail thread, waiting for a slot.
    ready: HashMap<Picture, Vec<u8>>,
    /// Covers that can't be read: placeholders from now on.
    broken: HashSet<Picture>,
}

impl Covers {
    pub fn new(thumbs: Thumbs) -> Covers {
        Covers {
            thumbs,
            slots: vec![None; COVER_SLOTS],
            frame: 0,
            asked: HashSet::new(),
            ready: HashMap::new(),
            broken: HashSet::new(),
        }
    }

    /// Call once a frame, before `slot`.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        for thumb in self.thumbs.finished() {
            self.asked.remove(&thumb.picture);
            match thumb.pixels {
                Some(pixels) => {
                    self.ready.insert(thumb.picture, pixels);
                }
                None => {
                    self.broken.insert(thumb.picture);
                }
            }
        }
    }

    /// True while thumbnails are on their way: the screen should keep
    /// drawing to show them as they come.
    pub fn is_loading(&self) -> bool {
        !self.asked.is_empty() || !self.ready.is_empty()
    }

    /// `cover` couldn't be read: it will never get a slot.
    pub fn is_broken(&self, cover: &Picture) -> bool {
        self.broken.contains(cover)
    }

    /// The slot holding `cover` for drawing this frame, if it is there yet.
    /// Asks for it otherwise, and adds an upload once it has arrived.
    pub fn slot(&mut self, cover: &Picture, uploads: &mut Vec<CoverUpload>) -> Option<usize> {
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|(p, _)| p == cover))
        {
            if let Some((_, used)) = &mut self.slots[i] {
                *used = self.frame;
            }
            return Some(i);
        }
        if self.broken.contains(cover) {
            return None;
        }
        if let Some(pixels) = self.ready.remove(cover) {
            let used: Vec<Option<u64>> = self
                .slots
                .iter()
                .map(|s| s.as_ref().map(|(_, u)| *u))
                .collect();
            let Some(slot) = free_slot(&used, self.frame) else {
                // Every slot is on screen this frame: try again next frame.
                self.ready.insert(cover.clone(), pixels);
                return None;
            };
            self.slots[slot] = Some((cover.clone(), self.frame));
            uploads.push(CoverUpload { slot, pixels });
            return Some(slot);
        }
        if self.asked.insert(cover.clone()) {
            self.thumbs.request(cover);
        }
        None
    }
}

/// An empty slot, or else the one drawn longest ago, never one already
/// drawn this frame. `used` is each slot's last frame. Pure.
pub fn free_slot(used: &[Option<u64>], frame: u64) -> Option<usize> {
    if let Some(empty) = used.iter().position(Option::is_none) {
        return Some(empty);
    }
    used.iter()
        .enumerate()
        .filter_map(|(i, u)| u.map(|u| (i, u)))
        .filter(|(_, u)| *u < frame)
        .min_by_key(|(_, u)| *u)
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_slots_first_then_the_oldest_not_on_screen() {
        assert_eq!(free_slot(&[Some(3), None, Some(1)], 5), Some(1));
        assert_eq!(free_slot(&[Some(4), Some(2), Some(3)], 5), Some(1));
        // All drawn this frame: none free.
        assert_eq!(free_slot(&[Some(5), Some(5)], 5), None);
    }
}
