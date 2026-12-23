//! What hayro has drawn for several tiles of a page at once.
//!
//! All render threads of a document use the same recordings. Who comes first
//! draws, the others wait for the result: they would have to decode the same
//! images, and that takes at least as long.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use blatt_render::{CancelToken, TileRequest};
use hayro::vello_cpu::RenderContext;

use crate::area::Area;

/// How long a recording is kept after its last tile.
///
/// The tiles of a view follow each other at once. Later ones are few, and not
/// worth the memory.
pub const KEEP: Duration = Duration::from_secs(1);

/// Most recordings to keep: two pages in view and one that is prepared ahead.
const MAX_RECORDINGS: usize = 3;

/// How often a waiting thread looks whether its tile is still needed.
const CANCEL_CHECK: Duration = Duration::from_millis(1);

/// The recordings of one document.
#[derive(Default)]
pub struct Recordings(Mutex<Vec<Kept>>);

struct Kept {
    recording: Arc<Recording>,
    used: Instant,
}

impl Kept {
    /// Returns whether a thread draws it, waits for it or takes a tile from it.
    fn is_in_use(&self) -> bool {
        Arc::strong_count(&self.recording) > 1
    }
}

/// A part of a page that can be rasterized tile by tile.
pub struct Recording {
    page: u32,
    scale: f32,
    pub area: Area,
    /// Empty until somebody has drawn it, and locked meanwhile.
    scene: Mutex<Option<RenderContext>>,
}

impl Recordings {
    /// Returns a recording that shows `tile`, or a new one of `area`.
    pub fn get(&self, req: &TileRequest, tile: &Area, area: Area) -> Arc<Recording> {
        let mut kept = self.lock();
        let used = Instant::now();
        if let Some(found) = kept.iter_mut().find(|k| k.recording.shows(req, tile)) {
            found.used = used;
            return Arc::clone(&found.recording);
        }
        // Nobody needs the old zoom any more.
        kept.retain(|k| k.recording.scale == req.scale);
        if kept.len() >= MAX_RECORDINGS
            && let Some(oldest) =
                (0..kept.len()).min_by_key(|&i| (kept[i].is_in_use(), kept[i].used))
        {
            kept.swap_remove(oldest);
        }
        let recording = Arc::new(Recording {
            page: req.page,
            scale: req.scale,
            area,
            scene: Mutex::default(),
        });
        kept.push(Kept {
            recording: Arc::clone(&recording),
            used,
        });
        recording
    }

    /// Frees what nobody has used for as long as [`KEEP`].
    pub fn free_unused(&self) {
        self.lock()
            .retain(|k| k.is_in_use() || k.used.elapsed() < KEEP);
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Kept>> {
        // Nothing under the lock can leave the list half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.lock().len()
    }
}

impl Recording {
    fn shows(&self, req: &TileRequest, tile: &Area) -> bool {
        self.page == req.page && self.scale == req.scale && self.area.contains(tile)
    }

    /// Returns the scene once no other thread uses it, or `None` if `cancel` is set before.
    ///
    /// Whoever finds it empty has to draw it.
    pub fn scene(&self, cancel: &CancelToken) -> Option<MutexGuard<'_, Option<RenderContext>>> {
        loop {
            match self.scene.try_lock() {
                Ok(scene) => return Some(scene),
                // hayro has panicked in another thread, so the scene is still empty.
                Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
                Err(TryLockError::WouldBlock) if cancel.is_cancelled() => return None,
                // Drawing can take half a second. If the user zooms meanwhile, this thread
                // is needed elsewhere, but a cancelled token wakes nobody.
                Err(TryLockError::WouldBlock) => thread::sleep(CANCEL_CHECK),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::Priority;

    use super::*;

    const BLOCK: Area = Area {
        x: 0,
        y: 0,
        width: 300,
        height: 200,
    };

    fn request(page: u32, scale: f32) -> TileRequest {
        TileRequest {
            page,
            scale,
            edge: 100,
            col: 0,
            row: 0,
            priority: Priority::Visible,
        }
    }

    fn tile(x: u32) -> Area {
        Area {
            x,
            y: 0,
            width: 100,
            height: 100,
        }
    }

    #[test]
    fn tiles_of_a_block_share_a_recording() {
        let recordings = Recordings::default();
        let get = |page, x, area| recordings.get(&request(page, 1.0), &tile(x), area);
        let first = get(0, 0, BLOCK);
        assert_eq!(first.area, BLOCK);
        assert!(Arc::ptr_eq(&first, &get(0, 200, BLOCK)));
        assert!(!Arc::ptr_eq(&first, &get(1, 0, BLOCK)), "another page");
        let beside = Area { x: 300, ..BLOCK };
        assert_eq!(get(0, 300, beside).area, beside);
        assert_eq!(recordings.count(), 3);
    }

    #[test]
    fn the_longest_unused_recording_makes_room() {
        let recordings = Recordings::default();
        let get = |page| {
            thread::sleep(Duration::from_millis(1));
            Arc::downgrade(&recordings.get(&request(page, 1.0), &tile(0), BLOCK))
        };
        let pages = [0, 1, 2].map(get);
        let in_use = pages[0].upgrade();
        get(1);
        get(3);
        assert_eq!(recordings.count(), MAX_RECORDINGS);
        let still_there = |page: usize| pages[page].strong_count() > 0;
        assert_eq!([0, 1, 2].map(still_there), [true, true, false]);
        drop(in_use);
        get(4);
        assert_eq!([0, 1, 2].map(still_there), [false, true, false]);
    }

    #[test]
    fn recordings_in_use_outlast_their_time() {
        let recordings = Recordings::default();
        let slow = recordings.get(&request(0, 1.0), &tile(0), BLOCK);
        recordings.get(&request(1, 1.0), &tile(0), BLOCK);
        recordings.free_unused();
        assert_eq!(recordings.count(), 2);
        thread::sleep(KEEP);
        recordings.free_unused();
        assert_eq!(recordings.count(), 1);
        drop(slow);
        recordings.free_unused();
        assert_eq!(recordings.count(), 0);
    }

    #[test]
    fn a_panic_leaves_the_scene_to_the_next_one() {
        let recordings = Recordings::default();
        let recording = recordings.get(&request(0, 1.0), &tile(0), BLOCK);
        let broken = Arc::clone(&recording);
        let drawing = thread::spawn(move || {
            let _scene = broken.scene(&CancelToken::new()).unwrap();
            panic!("a broken page");
        });
        assert!(drawing.join().is_err());
        assert!(recording.scene(&CancelToken::new()).unwrap().is_none());
    }

    #[test]
    fn zooming_frees_the_old_recordings() {
        let recordings = Recordings::default();
        for page in 0..3 {
            recordings.get(&request(page, 1.0), &tile(0), BLOCK);
        }
        recordings.get(&request(0, 1.5), &tile(0), BLOCK);
        assert_eq!(recordings.count(), 1);
    }
}
