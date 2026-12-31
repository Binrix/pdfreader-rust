//! Render tiles cut into GPU tiles.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use blatt_render::{Priority, Tile, TileRequest};

/// Identifies one render call: a tile of a page's render grid at one scale, as the page looked
/// at that time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RenderKey {
    pub page: u32,
    // Bits instead of the float, so keys can be hashed; equal zoom inputs give equal bits.
    scale_bits: u32,
    pub edge: u32,
    pub row: u32,
    pub col: u32,
    /// How often the page has changed, see [`Viewer::revise`](crate::Viewer::revise).
    pub revision: u32,
}

impl RenderKey {
    /// Creates a key for the render tile at `col`, `row` of a grid with `edge` pixels, on a page
    /// that has not changed.
    pub fn new(page: u32, scale: f32, edge: u32, col: u32, row: u32) -> Self {
        Self {
            page,
            scale_bits: scale.to_bits(),
            edge,
            row,
            col,
            revision: 0,
        }
    }

    /// Returns the same key for another revision of the page.
    #[must_use]
    pub fn at_revision(self, revision: u32) -> Self {
        Self { revision, ..self }
    }

    /// Returns the key a request renders, on a page that has not changed.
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

    /// Returns `true` if the key belongs to the render grid of `edge` pixels at exactly `scale`,
    /// in any revision of the page.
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
    fn bytes(&self) -> &[u8];

    /// Returns the bytes of all pixels to write them, in the same order.
    fn bytes_mut(&mut self) -> &mut [u8];
}

impl PixelBuffer for Vec<u8> {
    fn with_size(width: u32, height: u32) -> Self {
        vec![0; width as usize * height as usize * 4]
    }

    fn bytes(&self) -> &[u8] {
        self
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
    /// Revision of the page that the pixels show, as in [`RenderKey`].
    pub revision: u32,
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

    /// Returns the area of the tile on a page of `size` pixels after that has been turned
    /// clockwise by this many quarter turns, as x, y, width and height.
    pub(crate) fn area_after(&self, quarter_turns: u8, size: (u32, u32)) -> [u32; 4] {
        let (right, below) = (
            size.0.saturating_sub(self.x + self.width),
            size.1.saturating_sub(self.y + self.height),
        );
        match quarter_turns % 4 {
            0 => [self.x, self.y, self.width, self.height],
            1 => [below, self.x, self.height, self.width],
            2 => [right, below, self.width, self.height],
            _ => [self.y, right, self.height, self.width],
        }
    }
}

impl<P: PixelBuffer> GpuTile<P> {
    /// Returns the tile as it looks after its page has been turned clockwise by this many quarter
    /// turns. The page was `size` pixels large before.
    ///
    /// It stands in for the tile that is rendered anew, and still belongs to the old revision.
    #[must_use]
    pub fn turned(&self, quarter_turns: u8, size: (u32, u32)) -> Self {
        let [x, y, width, height] = self.area_after(quarter_turns, size);
        let mut pixels = P::with_size(width, height);
        turn(
            self.pixels.bytes(),
            self.width as usize,
            pixels.bytes_mut(),
            quarter_turns,
        );
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            x,
            y,
            width,
            height,
            pixels,
            ..*self
        }
    }
}

/// Several render threads cut at the same time.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Copies a picture that is `width` pixels wide, turned clockwise by this many quarter turns.
fn turn(from: &[u8], width: usize, to: &mut [u8], quarter_turns: u8) {
    /// Pixels along each side of the blocks that are copied one after the other. Whole rows
    /// would touch another part of the memory with every pixel, which takes twice as long.
    const BLOCK: usize = 32;

    let (from, _) = from.as_chunks::<4>();
    let (to, _) = to.as_chunks_mut::<4>();
    let height = from.len() / width.max(1);
    match quarter_turns % 4 {
        0 => to.copy_from_slice(from),
        2 => {
            for (to, from) in to.iter_mut().zip(from.iter().rev()) {
                *to = *from;
            }
        }
        quarter => {
            // The new picture is `height` pixels wide. Its rows are the old columns.
            for top in (0..width).step_by(BLOCK) {
                for left in (0..height).step_by(BLOCK) {
                    let right = (left + BLOCK).min(height);
                    for y in top..(top + BLOCK).min(width) {
                        let row = &mut to[y * height + left..y * height + right];
                        for (pixel, x) in row.iter_mut().zip(left..) {
                            *pixel = match quarter {
                                1 => from[(height - 1 - x) * width + y],
                                _ => from[x * width + width - 1 - y],
                            };
                        }
                    }
                }
            }
        }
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
                revision: key.revision,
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

        fn bytes(&self) -> &[u8] {
            &self.pixels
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

    /// Puts the pixels of tiles of 4 × 4 at most together to a picture of the page.
    fn picture(tiles: &[GpuTile<Vec<u8>>], width: u32, height: u32) -> Vec<[u8; 4]> {
        let mut out = vec![[0; 4]; (width * height) as usize];
        for tile in tiles {
            for (i, pixel) in tile.pixels.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as u32 % tile.width, i as u32 / tile.width);
                out[((tile.y + y) * width + tile.x + x) as usize] = *pixel;
            }
        }
        out
    }

    #[test]
    fn turned_tiles_form_the_turned_page() {
        // One tile on a page of its size, which ends within a block and within a GPU tile.
        let (width, height) = (70, 45);
        let whole = Tile {
            col: 0,
            row: 0,
            edge: 70,
            ..tile(width, height)
        };
        let key = RenderKey::new(3, 1.0, 70, 0, 0).at_revision(5);
        let tiles = cut::<Vec<u8>>(&whole, key, 40).unwrap();
        let (pixels, _) = whole.rgba.as_chunks::<4>();
        let at = |x: u32, y: u32| pixels[(y * width + x) as usize];
        for quarter_turns in 0..8 {
            let turned: Vec<_> = tiles
                .iter()
                .map(|t| t.turned(quarter_turns, (width, height)))
                .collect();
            let size = match quarter_turns % 2 {
                0 => (width, height),
                _ => (height, width),
            };
            let picture = picture(&turned, size.0, size.1);
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let expected = match quarter_turns % 4 {
                        0 => at(x, y),
                        1 => at(y, height - 1 - x),
                        2 => at(width - 1 - x, height - 1 - y),
                        _ => at(width - 1 - y, x),
                    };
                    assert_eq!(picture[(y * size.0 + x) as usize], expected);
                }
            }
            assert!(turned.iter().all(|t| (t.page, t.revision) == (3, 5)));
            assert!(turned.iter().zip(&tiles).all(|(new, old)| new.id > old.id));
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
        assert_ne!(k.at_revision(1), k);
    }
}
