//! Render tiles split into GPU tiles.

use std::sync::Arc;

use blatt_render::{Priority, Tile, TileRequest};

/// Identifies one render call: a tile of a page's render grid at one scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RenderKey {
    pub page: u32,
    // Bits instead of the float, so keys can be hashed; equal zoom inputs give equal bits.
    scale_bits: u32,
    pub edge: u32,
    pub row: u32,
    pub col: u32,
}

impl RenderKey {
    /// Creates a key for the render tile at `col`, `row` of a grid with `edge` pixels.
    pub fn new(page: u32, scale: f32, edge: u32, col: u32, row: u32) -> Self {
        Self {
            page,
            scale_bits: scale.to_bits(),
            edge,
            row,
            col,
        }
    }

    /// Returns the key a request renders.
    pub fn of(req: &TileRequest) -> Self {
        Self::new(req.page, req.scale, req.edge, req.col, req.row)
    }

    /// Returns the scale in device pixels per PDF point.
    pub fn scale(&self) -> f32 {
        f32::from_bits(self.scale_bits)
    }

    /// Returns `true` if the key belongs to exactly `scale`.
    pub fn has_scale(&self, scale: f32) -> bool {
        self.scale_bits == scale.to_bits()
    }

    /// Returns `true` if the key belongs to the render grid of `edge` pixels at exactly `scale`.
    pub fn is_level(&self, scale: f32, edge: u32) -> bool {
        self.has_scale(scale) && self.edge == edge
    }

    /// Builds the render request for this key.
    pub fn request(&self, priority: Priority) -> TileRequest {
        TileRequest {
            page: self.page,
            scale: self.scale(),
            edge: self.edge,
            col: self.col,
            row: self.row,
            priority,
        }
    }
}

/// A piece of a rendered tile, sized for one GPU texture.
#[derive(Debug)]
pub struct GpuTile {
    /// Unique for the lifetime of a [`Viewer`](crate::Viewer); a re-rendered tile gets a new id.
    pub id: u64,
    pub page: u32,
    /// Device pixels per PDF point the pixels were rendered at.
    pub scale: f32,
    /// Offset of the tile's top-left corner on the page, in pixels at `scale`.
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// RGBA8 pixels with premultiplied alpha, row-major, as the renderer delivered them.
    pub rgba: Vec<u8>,
}

/// Cuts a render tile into GPU tiles of at most `gpu_edge` pixels.
///
/// Returns `None` if the pixel buffer does not match the tile's size.
pub(crate) fn split(
    tile: &Tile,
    key: RenderKey,
    gpu_edge: u32,
    next_id: &mut u64,
) -> Option<Vec<Arc<GpuTile>>> {
    let (w, h) = (tile.width, tile.height);
    if w == 0 || h == 0 || tile.rgba.len() != w as usize * h as usize * 4 {
        return None;
    }
    let g = gpu_edge.max(1);
    // The key, not the tile, places the pixels: it is what the planner asked for.
    let (ox, oy) = (key.col * key.edge, key.row * key.edge);
    let stride = w as usize * 4;
    let mut out = Vec::with_capacity((w.div_ceil(g) * h.div_ceil(g)) as usize);
    for sy in (0..h).step_by(g as usize) {
        for sx in (0..w).step_by(g as usize) {
            let (pw, ph) = (g.min(w - sx), g.min(h - sy));
            let row_bytes = pw as usize * 4;
            let mut rgba = Vec::with_capacity(row_bytes * ph as usize);
            for y in sy..sy + ph {
                let start = y as usize * stride + sx as usize * 4;
                rgba.extend_from_slice(&tile.rgba[start..start + row_bytes]);
            }
            *next_id += 1;
            out.push(Arc::new(GpuTile {
                id: *next_id,
                page: key.page,
                scale: key.scale(),
                x: ox + sx,
                y: oy + sy,
                width: pw,
                height: ph,
                rgba,
            }));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(width: u32, height: u32) -> Tile {
        let mut rgba = Vec::new();
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[x as u8, y as u8, 0, 255]);
            }
        }
        Tile {
            page: 0,
            scale: 1.0,
            edge: 8,
            col: 1,
            row: 2,
            width,
            height,
            rgba,
        }
    }

    #[test]
    fn split_covers_the_tile_with_smaller_edge_pieces() {
        let key = RenderKey::new(0, 1.0, 8, 1, 2);
        let mut id = 0;
        let parts = split(&tile(8, 6), key, 4, &mut id).unwrap();
        let geo: Vec<_> = parts
            .iter()
            .map(|p| (p.x, p.y, p.width, p.height))
            .collect();
        assert_eq!(
            geo,
            [(8, 16, 4, 4), (12, 16, 4, 4), (8, 20, 4, 2), (12, 20, 4, 2)]
        );
        // First pixel of the bottom-right piece is tile pixel (4, 4).
        assert_eq!(&parts[3].rgba[..4], &[4, 4, 0, 255]);
        assert_eq!(parts[3].rgba.len(), 4 * 2 * 4);
        assert_eq!(id, 4);
    }

    #[test]
    fn split_rejects_mismatched_buffers() {
        let mut t = tile(8, 6);
        t.rgba.pop();
        let key = RenderKey::new(0, 1.0, 8, 1, 2);
        assert!(split(&t, key, 4, &mut 0).is_none());
    }

    #[test]
    fn keys_compare_scales_exactly() {
        let k = RenderKey::new(3, 1.5 * 1.25, 1024, 0, 0);
        assert!(k.has_scale(1.875));
        assert!(!k.has_scale(1.874_999));
        assert_eq!(RenderKey::of(&k.request(Priority::Visible)), k);
    }
}
