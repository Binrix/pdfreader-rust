//! Puts rendered tiles together to bitmaps for the printer.

use blatt_render::Tile;

/// Empty rows that are worth leaving out.
///
/// Paper is white by itself, and what is left out here is neither stored by the print queue nor
/// sent to the printer.
const GAP: usize = 128;

/// Empty rows that stay around the others.
///
/// Whoever scales a bitmap down mixes its outer rows with what is beyond. Letters that begin
/// right there would look cut off, for example in a PDF file “printed” by Windows.
const BORDER: usize = 16;

/// A bitmap in the layout that Windows expects, its first row on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture<'a> {
    pub width: u32,
    pub height: u32,
    /// Whether there is one byte per pixel, its brightness, instead of blue, green and red.
    pub is_gray: bool,
    /// Rows of whole blocks of four bytes.
    pub bytes: &'a [u8],
}

/// A page or a strip of it, the way it lies on the paper.
///
/// It takes one byte per pixel until the first color comes.
#[derive(Debug)]
pub struct Canvas {
    width: usize,
    is_gray: bool,
    row_bytes: usize,
    bytes: Vec<u8>,
}

impl Canvas {
    /// Makes an empty canvas of this many pixels.
    pub fn new(width: u32, height: u32) -> Self {
        let (width, height) = (width as usize, height as usize);
        let row_bytes = row_bytes(width, true);
        Self {
            width,
            is_gray: true,
            row_bytes,
            bytes: vec![255; row_bytes * height],
        }
    }

    /// Copies a tile to `x`, `y`, turned to the left if asked for.
    pub fn paste(&mut self, tile: &Tile, (x, y): (u32, u32), is_turned: bool) {
        let (pixels, _) = tile.rgba.as_chunks::<4>();
        if self.is_gray && !pixels.iter().all(|&[r, g, b, _]| r == g && g == b) {
            self.add_colors();
        }
        let (width, height) = (tile.width as usize, tile.height as usize);
        let start = x as usize * if self.is_gray { 1 } else { 3 };
        let rows = self.bytes.chunks_exact_mut(self.row_bytes);
        let rows = rows.skip(y as usize).map(|row| &mut row[start..]);
        if is_turned {
            // The right column becomes the first row.
            for (row, col) in rows.zip((0..width).rev()) {
                let column = pixels[col..].iter().step_by(width).take(height);
                write(row, column, self.is_gray);
            }
        } else {
            for (row, pixels) in rows.zip(pixels.chunks_exact(width.max(1))) {
                write(row, pixels.iter(), self.is_gray);
            }
        }
    }

    /// Goes on with three bytes per pixel.
    fn add_colors(&mut self) {
        let wide = row_bytes(self.width, false);
        let mut bytes = vec![255; self.bytes.len() / self.row_bytes * wide];
        let gray = self.bytes.chunks_exact(self.row_bytes);
        for (row, gray) in bytes.chunks_exact_mut(wide).zip(gray) {
            let (places, _) = row.as_chunks_mut::<3>();
            for (place, value) in places.iter_mut().zip(gray).take(self.width) {
                *place = [*value; 3];
            }
        }
        self.bytes = bytes;
        self.row_bytes = wide;
        self.is_gray = false;
    }

    /// Returns what is not empty, from top to bottom, each part with the number of its first row.
    pub fn parts(&self) -> Vec<(u32, Picture<'_>)> {
        // First and last row of each.
        let mut parts: Vec<(usize, usize)> = Vec::new();
        let rows = self.bytes.chunks_exact(self.row_bytes);
        let count = rows.len();
        for (y, _) in rows.enumerate().filter(|(_, row)| !is_white(row)) {
            match parts.last_mut() {
                Some((_, last)) if y - *last <= GAP => *last = y,
                _ => parts.push((y, y)),
            }
        }
        let picture = |(first, last): (usize, usize)| {
            let first = first.saturating_sub(BORDER);
            let end = (last + 1 + BORDER).min(count);
            let picture = Picture {
                width: self.width as u32,
                height: (end - first) as u32,
                is_gray: self.is_gray,
                bytes: &self.bytes[first * self.row_bytes..end * self.row_bytes],
            };
            (first as u32, picture)
        };
        parts.into_iter().map(picture).collect()
    }
}

/// Returns the length of a row, which Windows wants to be a multiple of four.
fn row_bytes(width: usize, is_gray: bool) -> usize {
    (width * if is_gray { 1 } else { 3 }).next_multiple_of(4)
}

fn is_white(row: &[u8]) -> bool {
    let (blocks, _) = row.as_chunks::<4>();
    blocks.iter().all(|block| *block == [255; 4])
}

/// Writes pixels to the start of a row. Rendered pages have a white ground, so none of them is
/// transparent.
fn write<'a>(row: &mut [u8], pixels: impl Iterator<Item = &'a [u8; 4]>, is_gray: bool) {
    if is_gray {
        for (byte, [value, ..]) in row.iter_mut().zip(pixels) {
            *byte = *value;
        }
    } else {
        let (places, _) = row.as_chunks_mut::<3>();
        for (place, &[r, g, b, _]) in places.iter_mut().zip(pixels) {
            *place = [b, g, r];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [u8; 4] = [255; 4];
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];

    fn tile(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Tile {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        Tile {
            page: 0,
            scale: 1.0,
            edge: width.max(height),
            col: 0,
            row: 0,
            width,
            height,
            rgba: places.flat_map(|(x, y)| pixel(x, y)).collect(),
        }
    }

    fn gray(value: u32) -> [u8; 4] {
        [value as u8, value as u8, value as u8, 255]
    }

    /// Returns first row and height of each part.
    fn rows(canvas: &Canvas) -> Vec<(u32, u32)> {
        let parts = canvas.parts().into_iter();
        parts.map(|(y, picture)| (y, picture.height)).collect()
    }

    #[test]
    fn large_gaps_are_left_out_but_for_a_border() {
        assert_eq!(rows(&Canvas::new(50, 900)), []);
        let mut canvas = Canvas::new(50, 900);
        let ink = |x, y| match (x, y) {
            // Two lines of text, one far below, and one at the very end.
            (10..20, 3) | (5..15, 100) | (49, 400..402) | (0, 899) => BLACK,
            _ => WHITE,
        };
        canvas.paste(&tile(50, 900, ink), (0, 0), false);
        assert_eq!(rows(&canvas), [(0, 117), (384, 34), (883, 17)]);
        let (_, middle) = canvas.parts()[1];
        assert_eq!(middle.width, 50);
        // Rows of 50 pixels take 52 bytes.
        assert_eq!(middle.bytes.len(), 34 * 52);
        assert_eq!(
            (middle.bytes[16 * 52 + 49], middle.bytes[15 * 52 + 49]),
            (0, 255)
        );
    }

    #[test]
    fn a_hint_of_color_is_not_white() {
        let mut canvas = Canvas::new(9, 9);
        let faint = |x, y| {
            if (x, y) == (4, 5) {
                [254, 255, 255, 255]
            } else {
                WHITE
            }
        };
        canvas.paste(&tile(9, 9, faint), (0, 0), false);
        assert_eq!(rows(&canvas), [(0, 9)]);
        assert!(!canvas.is_gray);
    }

    #[test]
    fn a_page_without_colors_takes_one_byte_per_pixel() {
        let mut canvas = Canvas::new(5, 2);
        canvas.paste(&tile(3, 2, |x, y| gray(y * 3 + x)), (2, 0), false);
        let (_, picture) = canvas.parts()[0];
        assert!(picture.is_gray);
        assert_eq!(
            picture.bytes,
            [
                255, 255, 0, 1, 2, 255, 255, 255, 255, 255, 3, 4, 5, 255, 255, 255
            ]
        );
    }

    #[test]
    fn colors_come_as_blue_green_red_and_keep_what_is_there() {
        let mut canvas = Canvas::new(3, 2);
        canvas.paste(&tile(1, 2, |_, y| gray(7 + y)), (0, 0), false);
        canvas.paste(&tile(1, 1, |_, _| RED), (2, 1), false);
        let (_, picture) = canvas.parts()[0];
        assert!(!picture.is_gray);
        assert_eq!(
            picture.bytes,
            [
                [7, 7, 7, 255, 255, 255, 255, 255, 255, 255, 255, 255],
                [8, 8, 8, 255, 255, 255, 0, 0, 255, 255, 255, 255],
            ]
            .concat()
        );
        // Gray tiles that come later are written the same way.
        canvas.paste(&tile(1, 1, |_, _| gray(9)), (1, 0), false);
        assert_eq!(canvas.parts()[0].1.bytes[3..6], [9, 9, 9]);
    }

    #[test]
    fn turning_moves_the_right_side_to_the_top() {
        // 0 1 2      2 5
        // 3 4 5  ->  1 4
        //            0 3
        let numbers = tile(3, 2, |x, y| gray(y * 3 + x));
        let mut canvas = Canvas::new(3, 4);
        canvas.paste(&numbers, (1, 1), true);
        assert_eq!(
            canvas.bytes[4..],
            [255, 2, 5, 255, 255, 1, 4, 255, 255, 0, 3, 255]
        );
        let mut canvas = Canvas::new(2, 3);
        canvas.paste(&tile(1, 1, |_, _| RED), (0, 0), true);
        canvas.paste(&numbers, (0, 0), true);
        assert_eq!(canvas.bytes[..8], [2, 2, 2, 5, 5, 5, 255, 255]);
    }
}
