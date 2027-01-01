//! Tile cache with a memory budget.

use std::collections::HashMap;
use std::sync::Arc;

use crate::gpu::{GpuTile, RenderKey};

/// How strongly the planner needs a cached tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Retention {
    /// On screen, as a sharp tile or as a fallback; never evicted.
    Protected,
    /// In the prefetch window; the value is its rank in the plan, 0 first.
    Prefetch(usize),
    /// Not needed right now, but cheap to keep and useful later, like a
    /// coarse page image.
    Spare,
    /// Not needed right now.
    Idle,
}

struct Entry<P> {
    tiles: Vec<Arc<GpuTile<P>>>,
    bytes: usize,
    last_used: u64,
    // Breaks ties between entries used in the same tick, so eviction is deterministic.
    seq: u64,
}

/// Rendered tiles by render key, with eviction against a byte budget.
pub(crate) struct TileCache<P> {
    entries: HashMap<RenderKey, Entry<P>>,
    bytes: usize,
    budget: usize,
    seq: u64,
}

impl<P> TileCache<P> {
    pub(crate) fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            bytes: 0,
            budget,
            seq: 0,
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
    }

    pub(crate) fn contains(&self, key: &RenderKey) -> bool {
        self.entries.contains_key(key)
    }

    /// Returns the bytes of pixels held for `key`, 0 if it is not cached.
    pub(crate) fn bytes_of(&self, key: &RenderKey) -> usize {
        self.entries.get(key).map_or(0, |e| e.bytes)
    }

    pub(crate) fn tiles(&self, key: &RenderKey) -> Option<&[Arc<GpuTile<P>>]> {
        self.entries.get(key).map(|e| e.tiles.as_slice())
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&RenderKey, &[Arc<GpuTile<P>>])> {
        self.entries.iter().map(|(k, e)| (k, e.tiles.as_slice()))
    }

    /// Returns all tiles whose keys are `wanted`. Their sizes have to stay the same.
    pub(crate) fn tiles_mut(
        &mut self,
        wanted: impl Fn(&RenderKey) -> bool,
    ) -> impl Iterator<Item = &mut Arc<GpuTile<P>>> {
        let entries = self.entries.iter_mut();
        let wanted = entries.filter(move |(key, _)| wanted(key));
        wanted.flat_map(|(_, entry)| &mut entry.tiles)
    }

    /// Marks `key` as used at `clock`.
    pub(crate) fn touch(&mut self, key: &RenderKey, clock: u64) {
        if let Some(e) = self.entries.get_mut(key) {
            e.last_used = e.last_used.max(clock);
        }
    }

    pub(crate) fn insert(&mut self, key: RenderKey, tiles: Vec<Arc<GpuTile<P>>>, clock: u64) {
        let bytes = tiles.iter().map(|t| t.bytes()).sum();
        self.seq += 1;
        let entry = Entry {
            tiles,
            bytes,
            last_used: clock,
            seq: self.seq,
        };
        self.bytes += bytes;
        if let Some(old) = self.entries.insert(key, entry) {
            self.bytes -= old.bytes;
        }
    }

    /// Removes all tiles of a page and returns them.
    pub(crate) fn take_page(&mut self, page: u32) -> Vec<(RenderKey, Vec<Arc<GpuTile<P>>>)> {
        let taken = self.entries.extract_if(|key, _| key.page == page);
        let mut out = Vec::new();
        for (key, entry) in taken {
            self.bytes -= entry.bytes;
            out.push((key, entry.tiles));
        }
        out
    }

    /// Gives all tiles new keys, or removes those for which `renamed` has none. No two may get the
    /// same one.
    pub(crate) fn rename(&mut self, renamed: impl Fn(RenderKey) -> Option<RenderKey>) {
        for (key, entry) in std::mem::take(&mut self.entries) {
            match renamed(key) {
                Some(key) => {
                    self.entries.insert(key, entry);
                }
                None => self.bytes -= entry.bytes,
            }
        }
    }

    /// Removes the tiles that `keep` does not want to keep.
    pub(crate) fn retain(&mut self, keep: impl Fn(&RenderKey) -> bool) {
        self.entries.retain(|key, entry| {
            let keep = keep(key);
            if !keep {
                self.bytes -= entry.bytes;
            }
            keep
        });
    }

    /// Evicts until the budget holds or only protected tiles are left.
    ///
    /// Idle tiles go first, then spare ones, each least recently used first;
    /// then prefetch tiles, last in the plan first. Returns the number of
    /// evicted render tiles.
    pub(crate) fn evict(&mut self, retention: impl Fn(&RenderKey) -> Retention) -> usize {
        let mut count = 0;
        while self.bytes > self.budget {
            let victim = self
                .entries
                .iter()
                .filter_map(|(k, e)| match retention(k) {
                    Retention::Protected => None,
                    Retention::Idle => Some(((0u8, e.last_used, e.seq), *k)),
                    Retention::Spare => Some(((1u8, e.last_used, e.seq), *k)),
                    Retention::Prefetch(rank) => Some(((2u8, u64::MAX - rank as u64, e.seq), *k)),
                })
                .min_by_key(|(order, _)| *order)
                .map(|(_, k)| k);
            let Some(key) = victim else { break };
            if let Some(old) = self.entries.remove(&key) {
                self.bytes -= old.bytes;
            }
            count += 1;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(col: u32) -> RenderKey {
        RenderKey::new(0, 1.0, 16, col, 0)
    }

    /// One tile of `pixels` pixels, 4 bytes each.
    fn tiles(id: u64, pixels: u32) -> Vec<Arc<GpuTile<()>>> {
        vec![Arc::new(GpuTile {
            id,
            scale: 1.0,
            x: 0,
            y: 0,
            width: pixels,
            height: 1,
            pixels: (),
        })]
    }

    fn filled(n: u32) -> TileCache<()> {
        let mut c = TileCache::new(usize::MAX);
        for col in 0..n {
            c.insert(key(col), tiles(u64::from(col), 25), u64::from(col));
        }
        c
    }

    #[test]
    fn idle_tiles_go_least_recently_used_first() {
        let mut c = filled(4);
        c.touch(&key(0), 10);
        c.set_budget(200);
        assert_eq!(c.evict(|_| Retention::Idle), 2);
        assert!(c.contains(&key(0)) && c.contains(&key(3)));
        assert_eq!((c.bytes(), c.len()), (200, 2));
    }

    #[test]
    fn eviction_order_is_idle_spare_prefetch() {
        let mut c = filled(5);
        let retention = |k: &RenderKey| match k.col {
            0 => Retention::Protected,
            1 => Retention::Prefetch(0),
            2 => Retention::Prefetch(1),
            3 => Retention::Spare,
            _ => Retention::Idle,
        };
        for (budget, evicted) in [(400, 4), (300, 3), (200, 2), (100, 1)] {
            c.set_budget(budget);
            assert_eq!(c.evict(retention), 1);
            assert!(!c.contains(&key(evicted)), "{evicted} at {budget} bytes");
        }
        assert!(c.contains(&key(0)));
        assert_eq!(c.bytes_of(&key(0)), 100);
        assert_eq!(c.bytes_of(&key(1)), 0);
    }

    #[test]
    fn protected_tiles_may_exceed_the_budget() {
        let mut c = filled(3);
        c.set_budget(0);
        assert_eq!(c.evict(|_| Retention::Protected), 0);
        assert_eq!(c.bytes(), 300);
    }

    #[test]
    fn removing_tiles_keeps_the_byte_count() {
        let mut c = filled(4);
        c.insert(RenderKey::new(1, 1.0, 16, 0, 0), tiles(9, 10), 0);
        c.retain(|k| k.page == 1 || k.col > 0);
        assert_eq!((c.bytes(), c.len()), (340, 4));
        assert_eq!(c.take_page(0).len(), 3);
        assert_eq!((c.bytes(), c.len()), (40, 1));
        assert!(c.take_page(0).is_empty());
    }

    #[test]
    fn replacing_an_entry_keeps_the_byte_count() {
        let mut c = filled(1);
        let old = Arc::downgrade(&c.tiles(&key(0)).unwrap()[0]);
        c.insert(key(0), tiles(9, 10), 5);
        assert_eq!((c.bytes(), c.len()), (40, 1));
        assert!(old.upgrade().is_none());
    }
}
