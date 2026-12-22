//! Render tiles cut into GPU tiles.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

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

/// Memory for the pixels of a [`GpuTile`].
///
/// The GUI chooses the type. If its toolkit can draw from it directly, the
/// render thread writes the only copy of the pixels, and the GUI thread just
/// passes it on.
pub trait PixelBuffer {
    /// Creates a buffer for `width` × `height` RGBA8 pixels of any color.
    fn with_size(width: u32, height: u32) -> Self;

    /// Returns the bytes of all pixels, row by row without gaps.
    fn bytes_mut(&mut self) -> &mut [u8];
}

impl PixelBuffer for Vec<u8> {
    fn with_size(width: u32, height: u32) -> Self {
        vec![0; width as usize * height as usize * 4]
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self
    }
}

/// A piece of a rendered tile, sized for one GPU texture.
#[derive(Debug)]
pub struct GpuTile<P> {
    /// Unique within the process; a tile rendered again gets a new id.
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
    pub pixels: P,
}

impl<P> GpuTile<P> {
    /// Returns the size of the pixels in bytes.
    pub fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

/// Cuts a render tile into GPU tiles of at most `gpu_edge` pixels, row by row.
///
/// Returns `None` if the pixel buffer does not match the tile's size.
pub(crate) fn cut<P: PixelBuffer>(
    tile: &Tile,
    key: RenderKey,
    gpu_edge: u32,
) -> Option<Vec<Arc<GpuTile<P>>>> {
    /// Several render threads cut at the same time.
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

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
            let mut pixels = P::with_size(pw, ph);
            let (left, row_bytes) = (sx as usize * 4, pw as usize * 4);
            let source = tile.rgba[sy as usize * stride..].chunks_exact(stride);
            for (to, from) in pixels.bytes_mut().chunks_exact_mut(row_bytes).zip(source) {
                to.copy_from_slice(&from[left..left + row_bytes]);
            }
            out.push(Arc::new(GpuTile {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                page: key.page,
                scale: key.scale(),
                x: ox + sx,
                y: oy + sy,
                width: pw,
                height: ph,
                pixels,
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

    /// Pixels that keep their size, as the buffers of GUI toolkits do.
    struct Sized {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    }

    impl PixelBuffer for Sized {
        fn with_size(width: u32, height: u32) -> Self {
            Self {
                width,
                height,
                pixels: Vec::with_size(width, height),
            }
        }

        fn bytes_mut(&mut self) -> &mut [u8] {
            &mut self.pixels
        }
    }

    #[test]
    fn pieces_cover_the_tile() {
        let key = RenderKey::new(0, 1.0, 8, 1, 2);
        let parts = cut::<Vec<u8>>(&tile(8, 6), key, 4).unwrap();
        let geo: Vec<_> = parts
            .iter()
            .map(|p| (p.x, p.y, p.width, p.height))
            .collect();
        assert_eq!(
            geo,
            [(8, 16, 4, 4), (12, 16, 4, 4), (8, 20, 4, 2), (12, 20, 4, 2)]
        );
        assert!(parts.windows(2).all(|p| p[0].id < p[1].id));
    }

    #[test]
    fn every_kind_of_buffer_gets_the_same_pixels() {
        let key = RenderKey::new(0, 1.0, 8, 1, 2);
        let source = tile(7, 6);
        let plain = cut::<Vec<u8>>(&source, key, 4).unwrap();
        let sized = cut::<Sized>(&source, key, 4).unwrap();
        assert_eq!((plain.len(), sized.len()), (4, 4));
        for (a, b) in plain.iter().zip(&sized) {
            assert_eq!((b.pixels.width, b.pixels.height), (b.width, b.height));
            assert_eq!(a.pixels, b.pixels.pixels);
            assert_eq!(a.bytes(), a.pixels.len());
            // The pixels of `tile` hold their own position.
            let expected = (0..a.height).flat_map(|y| {
                (0..a.width).flat_map(move |x| [(a.x - 8 + x) as u8, (a.y - 16 + y) as u8, 0, 255])
            });
            assert!(a.pixels.iter().copied().eq(expected));
        }
    }

    #[test]
    fn mismatched_buffers_are_rejected() {
        let mut t = tile(8, 6);
        t.rgba.pop();
        let key = RenderKey::new(0, 1.0, 8, 1, 2);
        assert!(cut::<Vec<u8>>(&t, key, 4).is_none());
    }

    #[test]
    fn keys_compare_scales_exactly() {
        let k = RenderKey::new(3, 1.5 * 1.25, 1024, 0, 0);
        assert!(k.has_scale(1.875));
        assert!(!k.has_scale(1.874_999));
        assert_eq!(RenderKey::of(&k.request(Priority::Visible)), k);
    }
}
