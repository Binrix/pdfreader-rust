//! Stand-ins from other levels for missing sharp tiles.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::cache::TileCache;
use crate::geom::Rect;
use crate::gpu::{GpuTile, RenderKey};
use crate::layout::Layout;
use crate::viewer::Drawable;

/// Orders stand-ins; lower is better.
pub(crate) type Rank = (u8, f64);

/// A cached render tile and its GPU tiles.
type Entry<'a, P> = (&'a RenderKey, &'a [Arc<GpuTile<P>>]);

/// What cached tiles of other levels contribute to the gaps of a view.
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
/// upscaled ones blur.
fn quality(s: f64, cur: f64) -> Rank {
    if s > cur { (0, s / cur) } else { (1, cur / s) }
}

/// Looks for cached tiles of other levels that fill the `missing` areas.
///
/// `missing` holds the page and the visible part of each missing sharp
/// tile of the current level (`scale`, `edge`).
pub(crate) fn scan<P>(
    cache: &TileCache<P>,
    layout: &Layout,
    scale: f32,
    edge: u32,
    missing: &[(u32, Rect)],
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
    let pages: HashSet<u32> = missing.iter().map(|(p, _)| *p).collect();
    let mut by_page: HashMap<u32, Vec<Entry<'_, P>>> = HashMap::new();
    for (key, tiles) in cache.iter() {
        if pages.contains(&key.page) && !key.is_level(scale, edge) && !tiles.is_empty() {
            by_page.entry(key.page).or_default().push((key, tiles));
        }
    }
    let cur = f64::from(scale);
    for &(page, clip) in missing {
        let Some(slot) = layout.page(page) else {
            continue;
        };
        // Covered area per level; tiles of one level never overlap, so areas add up.
        let mut areas: HashMap<(u32, u32), f64> = HashMap::new();
        for &(key, tiles) in by_page.get(&page).into_iter().flatten() {
            let s = f64::from(key.scale());
            let f = cur / s;
            let place = |t: &GpuTile<P>| {
                Rect::new(
                    slot.rect.x + f64::from(t.x) * f,
                    slot.rect.y + f64::from(t.y) * f,
                    f64::from(t.width) * f,
                    f64::from(t.height) * f,
                )
            };
            // Tiles are stored row by row, so the first and last span the render tile.
            let (first, last) = (place(&tiles[0]), place(&tiles[tiles.len() - 1]));
            let bounds = Rect::new(
                first.x,
                first.y,
                last.right() - first.x,
                last.bottom() - first.y,
            );
            if !bounds.intersects(&clip) {
                continue;
            }
            let rank = quality(s, cur);
            let mut area = 0.0;
            for t in tiles {
                let full = place(t);
                let Some(dst) = full.intersection(&clip) else {
                    continue;
                };
                area += dst.width * dst.height;
                if draw {
                    let src = Rect::new(
                        (dst.x - full.x) / f,
                        (dst.y - full.y) / f,
                        dst.width / f,
                        dst.height / f,
                    );
                    out.drawables.push((
                        rank,
                        Drawable {
                            tile: Arc::clone(t),
                            src,
                            dst,
                            sharp: false,
                        },
                    ));
                }
            }
            if area > 0.0 {
                out.in_use.insert(*key);
                *areas.entry((key.scale().to_bits(), key.edge)).or_default() += area;
            }
        }
        // Page sizes are rounded up to whole pixels per scale, so a scaled level
        // may miss up to a pixel along the page edge.
        let needed = clip.width * clip.height - (clip.width + clip.height);
        let covered = areas.values().any(|&a| a >= needed);
        if !covered && !out.uncovered.contains(&page) {
            out.uncovered.push(page);
        }
    }
    out
}
