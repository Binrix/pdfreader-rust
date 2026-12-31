//! Stand-ins from other levels and older revisions for missing sharp tiles.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use blatt_render::TileGrid;

use crate::cache::TileCache;
use crate::geom::Rect;
use crate::gpu::{GpuTile, RenderKey};
use crate::layout::{Layout, PageSlot};
use crate::viewer::Drawable;

/// Orders stand-ins; lower is better.
pub(crate) type Rank = (u8, f64);

/// A cached render tile and its GPU tiles.
type Entry<'a, P> = (RenderKey, &'a [Arc<GpuTile<P>>]);

/// Area in square pixels that rounding may cost when many small areas add up.
pub(crate) const ROUNDING: f64 = 0.01;

/// What other cached tiles contribute to the gaps of a view.
#[derive(Debug)]
pub(crate) struct Cover<P> {
    /// Stand-ins clipped to the gaps; empty unless asked for.
    pub(crate) drawables: Vec<(Rank, Drawable<P>)>,
    /// Render tiles that fill part of a gap.
    pub(crate) in_use: HashSet<RenderKey>,
    /// Pages with a gap that no single level fills, in the order of `missing`.
    pub(crate) uncovered: Vec<u32>,
}

/// Ranks a stand-in scale `s` for the current scale `cur`.
///
/// Any finer scale beats any coarser one: downscaled pixels stay crisp,
/// upscaled ones blur. The current scale itself is the best; tiles of it stand in if their page
/// looks different by now.
fn quality(s: f64, cur: f64) -> Rank {
    if s >= cur { (0, s / cur) } else { (1, cur / s) }
}

/// Sorts tiles from the best stand-ins for the scale `cur` to the worst, one level after the
/// other. Of two that are equally good, the one of the newer revision comes first.
pub(crate) fn sort<T>(entries: &mut [(RenderKey, T)], cur: f64) {
    entries.sort_unstable_by(|(a, _), (b, _)| {
        let rank = |key: &RenderKey| quality(f64::from(key.scale()), cur);
        compare(rank(a), rank(b))
            .then(b.revision.cmp(&a.revision))
            .then_with(|| a.cmp(b))
    });
}

/// Returns whether two tiles are of the same level and revision, so that they never overlap.
pub(crate) fn belong_together(a: &RenderKey, b: &RenderKey) -> bool {
    a.is_level(b.scale(), b.edge) && a.revision == b.revision
}

/// Compares two stand-ins; the better one is less.
pub(crate) fn compare(a: Rank, b: Rank) -> Ordering {
    a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
}

/// Looks for other cached tiles that fill the `missing` areas.
///
/// `missing` holds the key and the visible part of each missing sharp
/// tile, all of them of the current level. Levels are tried from the
/// best to the worst until one fills the gap by itself; the worse ones would
/// be hidden, yet cost memory and uploads.
pub(crate) fn scan<P>(
    cache: &TileCache<P>,
    layout: &Layout,
    missing: &[(RenderKey, Rect)],
    draw: bool,
) -> Cover<P> {
    let mut out = Cover {
        drawables: Vec::new(),
        in_use: HashSet::new(),
        uncovered: Vec::new(),
    };
    if missing.is_empty() {
        return out;
    }
    let cur = f64::from(layout.scale());
    let mut by_page: HashMap<u32, (RenderKey, Vec<Entry<'_, P>>)> = missing
        .iter()
        .map(|&(key, _)| (key.page, (key, Vec::new())))
        .collect();
    for (key, tiles) in cache.iter() {
        if let Some((missing, entries)) = by_page.get_mut(&key.page)
            && !belong_together(key, missing)
            && !tiles.is_empty()
        {
            entries.push((*key, tiles));
        }
    }
    for (_, entries) in by_page.values_mut() {
        sort(entries, cur);
    }
    for &(RenderKey { page, .. }, clip) in missing {
        let Some(slot) = layout.page(page) else {
            continue;
        };
        let mut levels = by_page[&page]
            .1
            .chunk_by(|(a, _), (b, _)| belong_together(a, b));
        let filled = levels.any(|level| fill(level, slot, clip, cur, draw, &mut out));
        if !filled && !out.uncovered.contains(&page) {
            out.uncovered.push(page);
        }
    }
    out
}

/// Puts tiles of one level where they belong at the current scale.
pub(crate) struct Placement {
    page: Rect,
    /// Current pixels per pixel of the level, across and down.
    fx: f64,
    fy: f64,
}

impl Placement {
    /// Prepares placing tiles of the level of `key` on the page `slot`.
    pub(crate) fn new(slot: &PageSlot, key: &RenderKey) -> Self {
        // Not the ratio of the scales: at each of them the page is stretched to whole pixels.
        let grid = TileGrid::with_edge(slot.size, key.scale(), key.edge);
        Self {
            page: slot.rect,
            fx: slot.rect.width / f64::from(grid.width_px),
            fy: slot.rect.height / f64::from(grid.height_px),
        }
    }

    /// Returns the area in the document of an area of the page in pixels of the level, given as
    /// x, y, width and height.
    pub(crate) fn place(&self, [x, y, width, height]: [u32; 4]) -> Rect {
        Rect::new(
            self.page.x + f64::from(x) * self.fx,
            self.page.y + f64::from(y) * self.fy,
            f64::from(width) * self.fx,
            f64::from(height) * self.fy,
        )
    }
}

/// Adds the tiles of one level that overlap `clip`; returns whether they fill it.
fn fill<P>(
    level: &[Entry<'_, P>],
    slot: &PageSlot,
    clip: Rect,
    cur: f64,
    draw: bool,
    out: &mut Cover<P>,
) -> bool {
    let Some((first, _)) = level.first() else {
        return false;
    };
    let placement = Placement::new(slot, first);
    let Placement { fx, fy, .. } = placement;
    let place = |x, y, width, height| placement.place([x, y, width, height]);
    let rank = quality(f64::from(first.scale()), cur);
    // Tiles of one level never overlap, so their areas add up.
    let mut covered = 0.0;
    for (key, tiles) in level {
        // Tiles are stored row by row, so the first and last span the render tile.
        let (head, tail) = (&tiles[0], &tiles[tiles.len() - 1]);
        let bounds = place(
            head.x,
            head.y,
            tail.x + tail.width - head.x,
            tail.y + tail.height - head.y,
        );
        if !bounds.intersects(&clip) {
            continue;
        }
        let before = covered;
        for t in *tiles {
            let full = place(t.x, t.y, t.width, t.height);
            let Some(dst) = full.intersection(&clip) else {
                continue;
            };
            covered += dst.width * dst.height;
            if draw {
                let src = Rect::new(
                    (dst.x - full.x) / fx,
                    (dst.y - full.y) / fy,
                    dst.width / fx,
                    dst.height / fy,
                );
                let drawable = Drawable {
                    page: key.page,
                    revision: key.revision,
                    tile: Arc::clone(t),
                    src,
                    dst,
                    sharp: false,
                };
                out.drawables.push((rank, drawable));
            }
        }
        if covered > before {
            out.in_use.insert(*key);
        }
    }
    covered > clip.width * clip.height - ROUNDING
}

#[cfg(test)]
mod tests {
    use blatt_render::{Size, Tile};

    use super::*;
    use crate::gpu;

    /// Repeatable numbers that look random.
    struct Dice(u32);

    impl Dice {
        fn below(&mut self, end: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (self.0 >> 16) % end
        }
    }

    const EDGE: u32 = 32;

    /// Fills a cache with most of the tiles of some levels of a page.
    fn cache(dice: &mut Dice, size: Size, scales: &[f32]) -> TileCache<()> {
        let mut cache = TileCache::new(usize::MAX);
        for &scale in scales {
            let grid = TileGrid::with_edge(size, scale, EDGE);
            for i in 0..grid.count() {
                let (col, row) = (i % grid.cols, i / grid.cols);
                if dice.below(8) == 0 {
                    continue;
                }
                let (width, height) = grid.tile_size(col, row);
                let tile = Tile {
                    page: 0,
                    scale,
                    edge: EDGE,
                    col,
                    row,
                    width,
                    height,
                    rgba: vec![0; (width * height * 4) as usize],
                };
                let key = RenderKey::new(0, scale, EDGE, col, row);
                cache.insert(key, gpu::cut(&tile, key, 8).unwrap(), 0);
            }
        }
        cache
    }

    impl gpu::PixelBuffer for () {
        fn with_size(_: u32, _: u32) -> Self {}

        fn bytes(&self) -> &[u8] {
            &[]
        }

        fn bytes_mut(&mut self) -> &mut [u8] {
            &mut []
        }
    }

    /// Returns which pixels of `clip` lie in one of `areas`, rounded outwards as the GUI does.
    fn pixels(areas: impl Iterator<Item = Rect>, clip: Rect) -> Vec<bool> {
        let (width, height) = (clip.width as usize, clip.height as usize);
        let mut out = vec![false; width * height];
        for r in areas {
            let range = |start: f64, end: f64, size: usize| {
                (start.floor().max(0.0) as usize).min(size)
                    ..(end.ceil().max(0.0) as usize).min(size)
            };
            for y in range(r.y - clip.y, r.bottom() - clip.y, height) {
                for x in range(r.x - clip.x, r.right() - clip.x, width) {
                    out[y * width + x] = true;
                }
            }
        }
        out
    }

    #[test]
    fn leaving_out_hidden_levels_leaves_no_holes() {
        let mut dice = Dice(1);
        let scales = [0.4, 0.77, 1.3, 1.9, 2.6];
        let mut left_out = 0;
        for round in 0..400 {
            let size = Size {
                width: 60.0 + dice.below(400) as f32 / 10.0,
                height: 60.0 + dice.below(400) as f32 / 10.0,
            };
            let cur = [1.0, 1.1, 1.45][dice.below(3) as usize];
            let layout = Layout::new(&[size], cur, 7.0);
            let page = layout.pages()[0].rect;
            let cache = cache(&mut dice, size, &scales);
            let mut side = |start: f64, length: f64| {
                let from = dice.below(length as u32);
                let to = from + 1 + dice.below(length as u32 - from);
                (start + f64::from(from), f64::from(to - from))
            };
            let ((x, width), (y, height)) = (side(page.x, page.width), side(page.y, page.height));
            let clip = Rect::new(x, y, width, height);

            let missing = RenderKey::new(0, cur, EDGE, 0, 0);
            let cover = scan(&cache, &layout, &[(missing, clip)], true);
            let drawn = pixels(cover.drawables.iter().map(|(_, d)| d.dst), clip);
            let mut every_level = Vec::new();
            for (key, tiles) in cache.iter() {
                let grid = TileGrid::with_edge(size, key.scale(), EDGE);
                let fx = page.width / f64::from(grid.width_px);
                let fy = page.height / f64::from(grid.height_px);
                every_level.extend(tiles.iter().filter_map(|t| {
                    Rect::new(
                        page.x + f64::from(t.x) * fx,
                        page.y + f64::from(t.y) * fy,
                        f64::from(t.width) * fx,
                        f64::from(t.height) * fy,
                    )
                    .intersection(&clip)
                }));
            }
            left_out += usize::from(cover.drawables.len() < every_level.len());
            let all = pixels(every_level.into_iter(), clip);
            assert!(drawn == all, "round {round}: {clip:?} of {size:?} at {cur}");
        }
        assert!(left_out > 100, "{left_out} rounds left something out");
    }
}
