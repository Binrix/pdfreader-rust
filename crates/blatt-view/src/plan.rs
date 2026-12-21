//! Which render tiles a viewport needs.

use blatt_render::TileGrid;

use crate::geom::Rect;
use crate::gpu::RenderKey;
use crate::layout::Layout;

/// One render tile the view needs.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Want {
    pub(crate) key: RenderKey,
    /// Area of the tile in document device pixels.
    pub(crate) rect: Rect,
    /// Distance of the tile's center to the viewport's center.
    pub(crate) dist: f64,
}

impl Want {
    /// Returns the size of the rendered pixels in bytes.
    pub(crate) fn bytes(&self) -> usize {
        self.rect.width as usize * self.rect.height as usize * 4
    }
}

/// Render tiles around a viewport, each list nearest first.
#[derive(Debug, Default)]
pub(crate) struct Wanted {
    pub(crate) visible: Vec<Want>,
    pub(crate) prefetch: Vec<Want>,
}

/// Lists the render tiles that overlap `viewport` or the prefetch window.
///
/// The window reaches `prefetch` viewport sizes beyond each side.
pub(crate) fn wanted(layout: &Layout, viewport: Rect, edge: u32, prefetch: f64) -> Wanted {
    let mut out = Wanted::default();
    if viewport.is_empty() {
        return out;
    }
    let prefetch = prefetch.max(0.0);
    let window = viewport.inflate(viewport.width * prefetch, viewport.height * prefetch);
    let center = viewport.center();
    let scale = layout.scale();
    let e = f64::from(edge);
    // Index range of tiles along one axis that can overlap [lo, hi).
    let span = |lo: f64, hi: f64, origin: f64, n: u32| {
        let first = ((lo - origin) / e).floor().max(0.0) as u32;
        let end = (((hi - origin) / e).ceil().max(0.0) as u32).min(n);
        first..end
    };
    for slot in layout.pages_in(window) {
        let grid = TileGrid::with_edge(slot.size, scale, edge);
        for row in span(window.y, window.bottom(), slot.rect.y, grid.rows) {
            for col in span(window.x, window.right(), slot.rect.x, grid.cols) {
                let (w, h) = grid.tile_size(col, row);
                let rect = Rect::new(
                    slot.rect.x + f64::from(col * edge),
                    slot.rect.y + f64::from(row * edge),
                    f64::from(w),
                    f64::from(h),
                );
                if !rect.intersects(&window) {
                    continue;
                }
                let c = rect.center();
                let want = Want {
                    key: RenderKey::new(slot.index, scale, edge, col, row),
                    rect,
                    dist: (c.x - center.x).hypot(c.y - center.y),
                };
                if rect.intersects(&viewport) {
                    out.visible.push(want);
                } else {
                    out.prefetch.push(want);
                }
            }
        }
    }
    let nearest = |a: &Want, b: &Want| a.dist.total_cmp(&b.dist).then(a.key.cmp(&b.key));
    out.visible.sort_by(nearest);
    out.prefetch.sort_by(nearest);
    out
}

#[cfg(test)]
mod tests {
    use blatt_render::Size;

    use super::*;

    const PAGE: Size = Size {
        width: 100.0,
        height: 140.0,
    };

    #[test]
    fn viewport_and_window_split_the_tiles() {
        // Pages at y = 10..150, 160..300, 310..450, ...; tiles of 64 px.
        let layout = Layout::new(&[PAGE; 10], 1.0, 10.0);
        let w = wanted(&layout, Rect::new(0.0, 160.0, 120.0, 100.0), 64, 1.0);
        // Page 1, rows 0 and 1 (160..288) cover the viewport 160..260.
        let visible: Vec<_> = w
            .visible
            .iter()
            .map(|w| (w.key.page, w.key.row, w.key.col))
            .collect();
        assert_eq!(visible.len(), 4);
        assert!(visible.iter().all(|&(p, r, _)| p == 1 && r < 2));
        // The window 60..360 reaches into pages 0 and 2 but not page 3.
        assert!(w.prefetch.iter().any(|w| w.key.page == 0));
        assert!(w.prefetch.iter().any(|w| w.key.page == 2));
        assert!(w.prefetch.iter().all(|w| w.key.page <= 2));
        assert!(w.prefetch.windows(2).all(|p| p[0].dist <= p[1].dist));
    }

    #[test]
    fn no_viewport_wants_nothing() {
        let layout = Layout::new(&[PAGE; 2], 1.0, 10.0);
        let w = wanted(&layout, Rect::default(), 64, 1.0);
        assert!(w.visible.is_empty() && w.prefetch.is_empty());
    }

    #[test]
    fn edge_tiles_are_smaller() {
        let layout = Layout::new(&[PAGE], 1.0, 0.0);
        let w = wanted(&layout, Rect::new(0.0, 0.0, 100.0, 140.0), 64, 0.0);
        let total: usize = w.visible.iter().map(Want::bytes).sum();
        assert_eq!(total, 100 * 140 * 4);
    }
}
