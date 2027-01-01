//! Compares what is on screen with what the viewer core asked for, pixel by pixel.
//!
//! ```text
//! blatt --check-pixels file.pdf
//! ```
//!
//! `--bench` only knows what the viewer core delivered. Whether Slint drew it
//! in the same frame shows only in the pixels: elements created one frame late
//! once put tiles in the wrong place for a moment, and no other test noticed.
//! The pixels are read after Slint has drawn a frame and before it is shown.
//! A snapshot of the window would not do, because it draws a frame of its own.

use std::path::PathBuf;

use blatt_view::{PixelBuffer, Rect};
use glow::HasContext;
use slint::GraphicsAPI;

use crate::app::with_app;
use crate::pixels::Drawable;

/// Rounding of blending on the GPU; anything beyond it is a wrong pixel.
const TOLERANCE: u8 = 4;
/// Side of the blocks whose average is compared where tiles are scaled.
const BLOCK: usize = 32;
/// Difference of block averages that no filter explains. Black instead of a page is 200 and more.
const BLOCK_TOLERANCE: u32 = 40;
/// What counts as light on a dark page, and the same as in the measurements in `docs/`.
const LIGHT: u8 = 60;
/// Pictures written per run; one bad frame usually explains the others.
const MAX_PICTURES: usize = 3;

/// How closely a pixel is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Known {
    /// Covered by something else, such as a scroll bar.
    No,
    /// Scaled by the GPU, so only the average of an area is comparable.
    Roughly,
    Exactly,
}

/// The picture a frame should show, in window pixels.
pub struct Expected {
    width: usize,
    height: usize,
    rgb: Vec<[u8; 3]>,
    known: Vec<Known>,
    /// Visible part of each page.
    pages: Vec<Rect>,
    /// Whether there are highlights painted into strips, and highlights made of elements,
    /// for matches and for selected text.
    pub highlights: [[bool; 2]; 2],
    /// Whether the target of a link is shown.
    pub shows_target: bool,
    /// Whether a marking in view is selected.
    pub shows_markings: bool,
    /// Whether the card of a note is there, or the sign of one that is not on the page yet.
    pub shows_notes: bool,
    /// Whether there are fields of a form in view, and whether somebody writes in one of them.
    pub shows_fields: bool,
    pub fills_field: bool,
    /// Whether the list of matches is beside the document.
    pub lists_matches: bool,
}

impl Expected {
    /// Creates a picture of which nothing is known yet.
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgb: vec![[0; 3]; width * height],
            known: vec![Known::No; width * height],
            pages: Vec::new(),
            highlights: Default::default(),
            shows_target: false,
            shows_markings: false,
            shows_notes: false,
            shows_fields: false,
            fills_field: false,
            lists_matches: false,
        }
    }

    /// Returns the pixel columns and rows of `area` inside `clip` and the picture.
    fn pixels(&self, area: Rect, clip: Rect) -> Option<[std::ops::Range<usize>; 2]> {
        let window = Rect::new(0.0, 0.0, self.width as f64, self.height as f64);
        let r = area.intersection(&clip)?.intersection(&window)?;
        let range = |from: f64, to: f64| from.round() as usize..to.round() as usize;
        Some([range(r.x, r.right()), range(r.y, r.bottom())])
    }

    /// Fills `area` with a color.
    pub fn fill(&mut self, area: Rect, clip: Rect, color: [u8; 3]) {
        self.paint(area, clip, |_, _, _| (color, Known::Exactly));
    }

    /// Puts an empty page at `area`.
    pub fn page(&mut self, area: Rect, clip: Rect) {
        self.fill(area, clip, [255; 3]);
        self.pages.push(area);
    }

    /// Lays a translucent color over `area`.
    pub fn blend(&mut self, area: Rect, clip: Rect, color: [u8; 3], alpha: f32) {
        self.paint(area, clip, |_, _, below| {
            let mix = |c: usize| {
                (f32::from(below.0[c]) * (1.0 - alpha) + f32::from(color[c]) * alpha).round() as u8
            };
            ([mix(0), mix(1), mix(2)], below.1)
        });
    }

    /// Excludes `area` from the comparison.
    pub fn ignore(&mut self, area: Rect) {
        self.ignore_within(area, area);
    }

    /// Excludes the part of `area` inside `clip` from the comparison.
    pub fn ignore_within(&mut self, area: Rect, clip: Rect) {
        self.paint(area, clip, |_, _, below| (below.0, Known::No));
    }

    /// Draws a picture of opaque RGBA pixels, `width` of them per row.
    pub fn image(&mut self, area: Rect, clip: Rect, rgba: &[u8], width: usize) {
        self.paint(area, clip, |x, y, _| {
            let i = (y * width + x) * 4;
            ([rgba[i], rgba[i + 1], rgba[i + 2]], Known::Exactly)
        });
    }

    /// Lays a picture of RGBA pixels with premultiplied alpha over `area`.
    pub fn overlay(&mut self, area: Rect, clip: Rect, rgba: &[u8], width: usize) {
        self.paint(area, clip, |x, y, below| {
            let i = (y * width + x) * 4;
            let rest = 255 - u32::from(rgba[i + 3]);
            let color = [0, 1, 2].map(|c| {
                let shining = (u32::from(below.0[c]) * rest + 127) / 255;
                rgba[i + c].saturating_add(shining as u8)
            });
            (color, if rest == 0 { Known::Exactly } else { below.1 })
        });
    }

    /// Draws a tile that `dst` places in the window.
    pub fn tile(&mut self, d: &Drawable, dst: Rect, clip: Rect) {
        let t = &d.tile;
        let rgba = t.pixels.bytes();
        if d.sharp {
            return self.image(dst, clip, rgba, t.width as usize);
        }
        let (fx, fy) = (d.src.width / dst.width, d.src.height / dst.height);
        // The window shows stand-ins rounded outwards, so that no hairlines stay open.
        let (left, top) = (dst.x.floor(), dst.y.floor());
        let area = Rect::new(
            left,
            top,
            dst.right().ceil() - left,
            dst.bottom().ceil() - top,
        );
        let sample = |offset: usize, before: f64, start: f64, factor: f64, size: u32| {
            let at = start + (offset as f64 + 0.5 - before) * factor;
            (at.max(0.0) as usize).min(size as usize - 1)
        };
        self.paint(area, clip, |x, y, _| {
            let x = sample(x, dst.x - left, d.src.x, fx, t.width);
            let y = sample(y, dst.y - top, d.src.y, fy, t.height);
            let i = (y * t.width as usize + x) * 4;
            ([rgba[i], rgba[i + 1], rgba[i + 2]], Known::Roughly)
        });
    }

    /// Sets the pixels of `area`; `pixel` gets their position in it and what is below.
    fn paint(
        &mut self,
        area: Rect,
        clip: Rect,
        pixel: impl Fn(usize, usize, ([u8; 3], Known)) -> ([u8; 3], Known),
    ) {
        let Some([columns, rows]) = self.pixels(area, clip) else {
            return;
        };
        let (left, top) = (area.x.round() as isize, area.y.round() as isize);
        for y in rows {
            for x in columns.clone() {
                let i = y * self.width + x;
                let inside = ((x as isize - left) as usize, (y as isize - top) as usize);
                (self.rgb[i], self.known[i]) =
                    pixel(inside.0, inside.1, (self.rgb[i], self.known[i]));
            }
        }
    }

    /// Counts light pixels at the edges of pages next to dark ones further inside.
    ///
    /// This looks at the screen alone. Tiles that are too light at their edges are not
    /// wrong for [`compare`](Self::compare). Paper that shines through is white or gray there; a
    /// yellow note at the edge of a page is no mistake.
    fn light_edges(&self, screen: &[u8]) -> usize {
        let light = |x: usize, y: usize| {
            let i = y * self.width + x;
            let color = &screen[i * 4..i * 4 + 3];
            (self.known[i] != Known::No).then(|| color.iter().all(|&c| c > LIGHT))
        };
        let differs = |edge: (usize, usize), inside: (usize, usize)| {
            light(edge.0, edge.1) == Some(true) && light(inside.0, inside.1) == Some(false)
        };
        let window = Rect::new(0.0, 0.0, self.width as f64, self.height as f64);
        let mut out = 0;
        for page in &self.pages {
            let Some([columns, rows]) = self.pixels(*page, window) else {
                continue;
            };
            let (right, bottom) = (page.right() as usize, page.bottom() as usize);
            for y in rows.clone().filter(|_| columns.len() > 2) {
                let (x0, x1) = (columns.start, columns.end - 1);
                out += usize::from(page.x >= 0.0 && differs((x0, y), (x0 + 1, y)));
                out += usize::from(columns.end == right && differs((x1, y), (x1 - 1, y)));
            }
            for x in columns.filter(|_| rows.len() > 2) {
                let (y0, y1) = (rows.start, rows.end - 1);
                out += usize::from(page.y >= 0.0 && differs((x, y0), (x, y0 + 1)));
                out += usize::from(rows.end == bottom && differs((x, y1), (x, y1 - 1)));
            }
        }
        out
    }

    /// Compares with the RGBA pixels on screen.
    fn compare(&self, screen: &[u8]) -> Difference {
        let mut out = Difference::default();
        let actual = |i: usize| [screen[i * 4], screen[i * 4 + 1], screen[i * 4 + 2]];
        for (i, known) in self.known.iter().enumerate() {
            if *known == Known::Exactly {
                let (a, b) = (actual(i), self.rgb[i]);
                if (0..3).any(|c| a[c].abs_diff(b[c]) > TOLERANCE) {
                    out.add(i % self.width, i / self.width);
                }
            }
        }
        let blocks = |length: usize| (0..(length + 1).saturating_sub(BLOCK)).step_by(BLOCK);
        for top in blocks(self.height) {
            for left in blocks(self.width) {
                let block = || {
                    (top..top + BLOCK)
                        .flat_map(|y| (left..left + BLOCK).map(move |x| y * self.width + x))
                };
                if !block().all(|i| self.known[i] == Known::Roughly) {
                    continue;
                }
                let differs = (0..3).any(|c| {
                    let sum = |f: &dyn Fn(usize) -> u8| -> u32 {
                        block().map(|i| u32::from(f(i))).sum::<u32>() / (BLOCK * BLOCK) as u32
                    };
                    sum(&|i| actual(i)[c]).abs_diff(sum(&|i| self.rgb[i][c])) > BLOCK_TOLERANCE
                });
                if differs {
                    block().for_each(|i| out.add(i % self.width, i / self.width));
                }
            }
        }
        out
    }
}

/// Where a frame differs from what it should show.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Difference {
    pixels: usize,
    /// First and last wrong column and row.
    bounds: Option<[usize; 4]>,
}

impl Difference {
    fn add(&mut self, x: usize, y: usize) {
        self.pixels += 1;
        let [x0, y0, x1, y1] = self.bounds.unwrap_or([x, y, x, y]);
        self.bounds = Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)]);
    }
}

/// Checks every frame from now on.
pub fn install() {
    let folder = std::env::temp_dir().join(format!("blatt-pixels-{}", std::process::id()));
    with_app(|app| app.check = Some(PixelCheck::new(folder)));
}

/// Prints the result and returns whether every frame was right.
///
/// A check that has seen no frame, or was never installed, has not passed.
pub fn passed() -> bool {
    let mut passed = false;
    with_app(|app| passed = app.check.as_ref().is_some_and(PixelCheck::report));
    passed
}

/// Checks every frame of a run and remembers what was wrong.
pub struct PixelCheck {
    gl: Option<glow::Context>,
    screen: Vec<u8>,
    frames: usize,
    /// Frames with highlights painted into strips, and with highlights made of elements,
    /// for matches and for selected text.
    highlighted: [[usize; 2]; 2],
    /// Frames with both matches and selected text.
    mixed: usize,
    /// Frames with the target of a link.
    targets: usize,
    /// Frames with a selected marking.
    markings: usize,
    /// Frames with the card of a note, or with a sign that is not on the page yet.
    notes: usize,
    /// Frames with fields of a form, and with one that is being filled in.
    fields: (usize, usize),
    /// Frames with the list of matches.
    lists: usize,
    /// Frames with light pixels at the edges of dark pages, and the most in one of them.
    light_edges: (usize, usize),
    wrong: Vec<(usize, Difference)>,
    folder: PathBuf,
}

impl PixelCheck {
    /// Creates a check that writes pictures of the first wrong frames to `folder`.
    fn new(folder: PathBuf) -> Self {
        Self {
            gl: None,
            screen: Vec::new(),
            frames: 0,
            highlighted: Default::default(),
            mixed: 0,
            targets: 0,
            markings: 0,
            notes: 0,
            fields: (0, 0),
            lists: 0,
            light_edges: (0, 0),
            wrong: Vec::new(),
            folder,
        }
    }

    /// Compares the frame Slint has just drawn with `expected`.
    ///
    /// Call this only while Slint reports `RenderingState::AfterRendering`.
    pub fn frame(&mut self, api: &GraphicsAPI, expected: &Expected) {
        self.frames += 1;
        let counts = self.highlighted.as_flattened_mut().iter_mut();
        for (count, &shown) in counts.zip(expected.highlights.as_flattened()) {
            *count += usize::from(shown);
        }
        self.mixed += usize::from(
            expected
                .highlights
                .iter()
                .all(|forms| forms.contains(&true)),
        );
        self.targets += usize::from(expected.shows_target);
        self.markings += usize::from(expected.shows_markings);
        self.notes += usize::from(expected.shows_notes);
        self.fields.0 += usize::from(expected.shows_fields);
        self.fields.1 += usize::from(expected.fills_field);
        self.lists += usize::from(expected.lists_matches);
        if !self.read_screen(api, expected.width, expected.height) {
            return;
        }
        let light = expected.light_edges(&self.screen);
        self.light_edges.0 += usize::from(light > 0);
        self.light_edges.1 = self.light_edges.1.max(light);
        let difference = expected.compare(&self.screen);
        if difference.pixels == 0 {
            return;
        }
        if self.wrong.len() < MAX_PICTURES
            && let Err(e) = self.write_pictures(expected)
        {
            println!("CHECK cannot write pictures: {e}");
        }
        self.wrong.push((self.frames, difference));
    }

    /// Reads the back buffer, top row first.
    #[expect(
        unsafe_code,
        reason = "OpenGL has no safe interface, and only it knows the pixels of the frame about \
                  to be shown. This module is compiled only with the feature `pixel-check`."
    )]
    fn read_screen(&mut self, api: &GraphicsAPI, width: usize, height: usize) -> bool {
        let GraphicsAPI::NativeOpenGL { get_proc_address } = api else {
            return false;
        };
        let gl = self.gl.get_or_insert_with(|| {
            // SAFETY: Slint's context is current during the rendering notifier, and the
            // addresses come from that context.
            unsafe { glow::Context::from_loader_function_cstr(get_proc_address) }
        });
        let row = width * 4;
        let mut upside_down = vec![0; row * height];
        // SAFETY: The context is current. The buffer holds four bytes for each of the pixels
        // asked for, which with RGBA leaves no padding between rows. Reading changes no state.
        unsafe {
            gl.read_pixels(
                0,
                0,
                width as i32,
                height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut upside_down)),
            );
        }
        self.screen.clear();
        for line in upside_down.chunks_exact(row).rev() {
            self.screen.extend_from_slice(line);
        }
        true
    }

    fn write_pictures(&self, expected: &Expected) -> Result<(), png::EncodingError> {
        std::fs::create_dir_all(&self.folder)?;
        let write = |name: &str, rgb: Vec<u8>| {
            let path = self.folder.join(format!("{:05}-{name}.png", self.frames));
            let file = std::io::BufWriter::new(std::fs::File::create(path)?);
            let mut encoder =
                png::Encoder::new(file, expected.width as u32, expected.height as u32);
            encoder.set_color(png::ColorType::Rgb);
            encoder.write_header()?.write_image_data(&rgb)
        };
        let screen = self
            .screen
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2]]);
        write("screen", screen.collect())?;
        write("expected", expected.rgb.as_flattened().to_vec())
    }

    /// Prints the result and returns whether every frame was right.
    fn report(&self) -> bool {
        println!("CHECK {} of {} frames wrong", self.wrong.len(), self.frames);
        let [hits, selected] = self.highlighted;
        for (name, [strips, elements]) in [("HIGHLIGHTS", hits), ("SELECTION", selected)] {
            println!("{name} in strips {strips} | in elements {elements} frames");
        }
        println!("MIXED {} frames", self.mixed);
        println!("TARGETS {} frames", self.targets);
        println!("MARKINGS {} frames", self.markings);
        println!("NOTES {} frames", self.notes);
        let (shown, filled) = self.fields;
        println!("FIELDS in view {shown} | filled in {filled} frames");
        println!("LISTS {} frames", self.lists);
        let (frames, most) = self.light_edges;
        println!("EDGES light in {frames} frames | at most {most} pixels");
        for (frame, d) in self.wrong.iter().take(10) {
            println!(
                "  frame {frame}: {} pixels within {:?}",
                d.pixels,
                d.bounds.unwrap_or_default()
            );
        }
        if !self.wrong.is_empty() {
            println!("  pictures in {}", self.folder.display());
        }
        self.gl.is_some() && self.frames > 0 && self.wrong.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blatt_view::PixelBuffer;

    use super::*;
    use crate::pixels::{GpuTile, Pixels};

    const ALL: Rect = Rect::new(0.0, 0.0, 1000.0, 1000.0);

    fn screen(width: usize, height: usize, color: impl Fn(usize, usize) -> [u8; 3]) -> Vec<u8> {
        (0..width * height)
            .flat_map(|i| {
                let [r, g, b] = color(i % width, i / width);
                [r, g, b, 255]
            })
            .collect()
    }

    fn checkered(sharp: bool, size: f64) -> Drawable {
        let mut pixels = Pixels::with_size(2, 2);
        let shades = screen(2, 2, |x, y| [(x + 2 * y) as u8 * 80; 3]);
        pixels.bytes_mut().copy_from_slice(&shades);
        let tile = GpuTile {
            id: 1,
            scale: 1.0,
            x: 0,
            y: 0,
            width: 2,
            height: 2,
            pixels,
        };
        Drawable {
            page: 0,
            revision: 0,
            tile: Arc::new(tile),
            src: Rect::new(0.0, 0.0, 2.0, 2.0),
            dst: Rect::new(0.0, 0.0, size, size),
            sharp,
        }
    }

    #[test]
    fn a_check_that_never_ran_has_not_passed() {
        assert!(!passed());
        assert!(!PixelCheck::new(PathBuf::new()).report());
    }

    #[test]
    fn light_edges_of_dark_pages_are_counted() {
        let mut e = Expected::new(10, 10);
        let page = Rect::new(2.0, 3.0, 6.0, 5.0);
        e.page(page, ALL);
        let inside = |x, y| (2..8).contains(&x) && (3..8).contains(&y);
        let on_desk = |shade: &dyn Fn(usize, usize) -> u8| {
            screen(10, 10, |x, y| {
                [if inside(x, y) { shade(x, y) } else { 200 }; 3]
            })
        };
        assert_eq!(e.light_edges(&on_desk(&|_, _| 0)), 0);
        assert_eq!(e.light_edges(&on_desk(&|_, _| 255)), 0, "a light page");
        assert_eq!(e.light_edges(&on_desk(&|x, _| (x == 7) as u8 * 255)), 5);
        assert_eq!(e.light_edges(&on_desk(&|_, y| (y == 3) as u8 * 255)), 6);
        e.ignore(Rect::new(7.0, 0.0, 1.0, 9.0));
        assert_eq!(e.light_edges(&on_desk(&|x, _| (x == 7) as u8 * 255)), 0);
    }

    #[test]
    fn unknown_pixels_never_count() {
        let mut e = Expected::new(4, 4);
        assert_eq!(e.compare(&screen(4, 4, |_, _| [9; 3])).pixels, 0);
        e.fill(ALL, ALL, [255; 3]);
        e.ignore(Rect::new(1.0, 0.0, 9.0, 9.0));
        let d = e.compare(&screen(4, 4, |_, _| [9; 3]));
        assert_eq!(d.pixels, 4);
        assert_eq!(d.bounds, Some([0, 0, 0, 3]));
    }

    #[test]
    fn a_sharp_tile_one_pixel_off_is_noticed() {
        let d = checkered(true, 2.0);
        let mut e = Expected::new(4, 4);
        e.tile(&d, Rect::new(-1.0, 1.0, 2.0, 2.0), ALL);
        let value = |x: usize, y: usize| [((x + 2 * y) * 80) as u8; 3];
        let right = screen(4, 4, |x, y| value(x + 1, y.wrapping_sub(1) % 2));
        assert_eq!(e.compare(&right).pixels, 0);
        let shifted = screen(4, 4, |x, y| value(x + 1, y % 2));
        assert_eq!(e.compare(&shifted).pixels, 2);
    }

    #[test]
    fn scaled_tiles_are_compared_by_area() {
        let d = checkered(false, 128.0);
        let mut e = Expected::new(200, 200);
        e.tile(&d, d.dst, ALL);
        let blurred = |x: usize, y: usize| [((x / 64 + 2 * (y / 64)) * 80 + x % 3) as u8; 3];
        assert_eq!(e.compare(&screen(200, 200, blurred)).pixels, 0);
        let black = screen(200, 200, |_, _| [0; 3]);
        assert!(e.compare(&black).pixels > 64 * 64);
    }

    #[test]
    fn scaled_tiles_reach_the_edge_of_a_page_whose_size_was_rounded_up() {
        let mut d = checkered(false, 63.3);
        let tile = Arc::get_mut(&mut d.tile).unwrap();
        tile.pixels.bytes_mut().fill(0);
        let mut e = Expected::new(64, 64);
        e.fill(ALL, ALL, [255; 3]);
        e.tile(&d, d.dst, ALL);
        assert_eq!(e.compare(&screen(64, 64, |_, _| [0; 3])).pixels, 0);
    }

    #[test]
    fn the_last_blocks_are_compared_too() {
        let d = checkered(false, 64.0);
        let mut e = Expected::new(64, 64);
        e.tile(&d, d.dst, ALL);
        let inverted = screen(64, 64, |x, y| {
            [255 - ((x / 32 + 2 * (y / 32)) * 80) as u8; 3]
        });
        // The blocks of the shades 80 and 160 differ by 95 as well.
        assert_eq!(e.compare(&inverted).pixels, 64 * 64);
    }

    #[test]
    fn blending_keeps_what_is_known() {
        let mut e = Expected::new(2, 1);
        e.fill(Rect::new(0.0, 0.0, 1.0, 1.0), ALL, [100; 3]);
        e.blend(ALL, ALL, [200; 3], 0.5);
        assert_eq!(e.known, [Known::Exactly, Known::No]);
        assert_eq!(e.rgb[0], [150; 3]);
    }
}
