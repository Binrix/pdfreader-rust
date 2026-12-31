//! Highlights painted into images, for pages with too many of them for elements.
//!
//! Slint draws every element anew in every frame, and thousands of highlights
//! take longer than that. An image costs its pixels only once. It covers a
//! strip across the page rather than all of it, so that a large page is painted
//! bit by bit while it scrolls into view.

use std::ops::Range;
use std::rc::Rc;

use blatt_doc::Pages;
use blatt_view::{PageSlot, PixelBuffer, Point, Rect};
use slint::{Color, Image, ModelRc, VecModel};

use crate::Area;
use crate::pixels::Pixels;
use crate::rows::{self, Change};
use crate::turns::Turn;

/// Height of a strip in pixels. Between 128 and 512 it makes no difference.
const HEIGHT: f64 = 256.0;
/// Largest page to paint, about twice the pixels of a screen. It limits the memory of the strips.
const MAX_PIXELS: f64 = 8.0 * 1024.0 * 1024.0;

/// Areas to highlight on the pages of a document.
pub trait Marks {
    /// Most pixels a page may have for each of its highlights to be painted.
    ///
    /// Images are always faster to draw. With fewer highlights than this, painting
    /// them makes the first frame longer than creating the elements does.
    const PIXELS_PER_MARK: f64;

    /// Returns the areas on a page, in points of the opened file.
    fn areas(&self, page: u32) -> &[blatt_text::Rect];

    /// Returns a number that is another one whenever [`areas`](Self::areas) are others.
    fn version(&self, page: u32) -> u64;

    /// Returns which of the areas have a highlight of their own and must not get a second one.
    fn left_out(&self, page: u32) -> Range<usize>;

    /// Returns a number that is another one whenever `strip` has to look different.
    ///
    /// The strip is a part of `page` and relative to it; `turn` tells how that has been turned.
    fn strip_version(&self, page: &PageSlot, turn: Turn, strip: Rect) -> u64;
}

/// Which part of the document is in view, in document pixels.
#[derive(Debug, Clone, Copy)]
pub struct Scene<'a> {
    pub pages: &'a [PageSlot],
    pub viewport: Rect,
    /// Device pixels per point.
    pub scale: f32,
    /// What positions in the window refer to.
    pub origin: Point,
    /// How far each page has been turned since the document was opened.
    pub turned: &'a Pages,
}

impl Scene<'_> {
    /// Returns how far a page has been turned.
    pub fn turn(&self, page: &PageSlot) -> Turn {
        Turn::of(self.turned, page)
    }
}

/// Tells strips apart. One with another key has to be painted anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    page: u32,
    /// Counted from the top of the page.
    strip: u32,
    /// See [`Marks::strip_version`].
    version: u64,
}

/// The strips in the document view.
pub struct Strips {
    keys: Vec<Key>,
    /// Painted area of each strip, relative to its page.
    areas: Vec<Rect>,
    /// Scale and color of all images.
    look: Option<(f32, Color)>,
    image_model: Rc<VecModel<Image>>,
    area_model: Rc<VecModel<Area>>,
}

impl Strips {
    /// Creates an empty list.
    pub fn new() -> Self {
        Self {
            keys: Vec::new(),
            areas: Vec::new(),
            look: None,
            image_model: Rc::default(),
            area_model: Rc::default(),
        }
    }

    /// Returns the model with one image per strip.
    pub fn images(&self) -> ModelRc<Image> {
        self.image_model.clone().into()
    }

    /// Returns the model with the area of each strip, in the same order as the images.
    pub fn areas(&self) -> ModelRc<Area> {
        self.area_model.clone().into()
    }

    /// Shows the marks on `pages`, which are some of those in `scene`.
    ///
    /// Call [`clear`](Self::clear) before showing marks whose versions may be the
    /// same without the areas being the same. Returns the number of strips painted.
    pub fn show(
        &mut self,
        scene: &Scene,
        pages: &[PageSlot],
        marks: &impl Marks,
        color: Color,
    ) -> usize {
        let look = Some((scene.scale, color));
        if self.look != look {
            self.clear();
            self.look = look;
        }
        let keys = keys(scene, pages, marks);
        let page = |key: Key| pages.iter().find(|p| p.index == key.page);
        let place = |key: Key, area: Rect| {
            let page = page(key).map_or(Rect::default(), |p| p.rect);
            Area::from(Rect {
                x: page.x + area.x - scene.origin.x,
                y: page.y + area.y - scene.origin.y,
                ..area
            })
        };
        let mut painted = 0;
        rows::sync(&mut self.keys, &keys, |change| match change {
            Change::Remove(row) => {
                self.areas.remove(row);
                self.image_model.remove(row);
                self.area_model.remove(row);
            }
            Change::Insert(row, key) => {
                let marks = page(key).map_or(Vec::new(), |page| {
                    marks_in(marks, key, page, scene.turn(page))
                });
                let area = marks.iter().copied().reduce(Rect::union);
                let area = area.unwrap_or_default();
                self.areas.insert(row, area);
                // The area first: an element reads it as soon as its image exists.
                self.area_model.insert(row, place(key, area));
                self.image_model
                    .insert(row, paint(&marks, area, color).image());
                painted += 1;
            }
        });
        for (row, &key) in self.keys.iter().enumerate() {
            rows::update(&*self.area_model, row, place(key, self.areas[row]));
        }
        painted
    }

    /// Removes all strips.
    pub fn clear(&mut self) {
        self.keys.clear();
        self.areas.clear();
        self.image_model.clear();
        self.area_model.clear();
    }

    /// Returns whether no strip is shown.
    #[cfg(feature = "pixel-check")]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

/// Returns whether a page with this many highlights is better painted than made of elements.
pub fn pays_off<M: Marks>(page: &PageSlot, marks: usize) -> bool {
    let pixels = page.rect.width * page.rect.height;
    pixels <= MAX_PIXELS && pixels <= marks as f64 * M::PIXELS_PER_MARK
}

/// Returns the area of a highlight in shares of the size of its page, which has been turned.
///
/// Unlike points, they need no scale. The picture of a page is stretched to
/// whole pixels, so there would be two, and they differ from page to page.
pub fn share(r: &blatt_text::Rect, page: &PageSlot, turn: Turn) -> Area {
    let (r, size) = (turn.area_shown(r), page.size);
    Area {
        x: r.x0 / size.width,
        y: r.y0 / size.height,
        width: r.width() / size.width,
        height: r.height() / size.height,
    }
}

/// Returns the area of a highlight in whole device pixels, relative to its page.
///
/// This is the same calculation as in `Hit` in `document-view.slint`, down to
/// the types: rounded differently, highlights would jump when a page changes
/// from elements to strips. Slint multiplies with 64 bits and rounds with 32.
pub fn on_pixels(r: &blatt_text::Rect, page: &PageSlot, turn: Turn) -> Rect {
    let r = share(r, page, turn);
    let (x, y) = (f64::from(r.x), f64::from(r.y));
    let round = |pixels: f64| f64::from((pixels as f32).round());
    let across = |share: f64| round(share * page.rect.width);
    let down = |share: f64| round(share * page.rect.height);
    let (left, top) = (across(x), down(y));
    Rect::new(
        left,
        top,
        across(x + f64::from(r.width)) - left,
        down(y + f64::from(r.height)) - top,
    )
}

/// Returns the strips of `pages` that are in view, in ascending order.
fn keys(scene: &Scene, pages: &[PageSlot], marks: &impl Marks) -> Vec<Key> {
    let mut out = Vec::new();
    for page in pages {
        let Some(visible) = scene.viewport.intersection(&page.rect) else {
            continue;
        };
        let top = visible.y - page.rect.y;
        let strips = (top / HEIGHT) as u32..((top + visible.height) / HEIGHT).ceil() as u32;
        out.extend(strips.map(|strip| Key {
            page: page.index,
            strip,
            version: marks.strip_version(page, scene.turn(page), area_of(strip, page)),
        }));
    }
    out
}

/// Returns the area of a strip, relative to its page.
fn area_of(strip: u32, page: &PageSlot) -> Rect {
    let top = f64::from(strip) * HEIGHT;
    Rect::new(
        0.0,
        top,
        page.rect.width,
        HEIGHT.min(page.rect.height - top),
    )
}

/// Returns the highlights in a strip of `page`, cut off at its edges.
fn marks_in(marks: &impl Marks, key: Key, page: &PageSlot, turn: Turn) -> Vec<Rect> {
    let strip = area_of(key.strip, page);
    let left_out = marks.left_out(key.page);
    let areas = marks.areas(key.page).iter().enumerate();
    areas
        .filter(|(i, _)| !left_out.contains(i))
        .filter_map(|(_, r)| on_pixels(r, page, turn).intersection(&strip))
        .collect()
}

/// Paints `marks` into a transparent picture of `area`, which contains them all.
///
/// Where they overlap, the color is laid on several times, as with elements.
fn paint(marks: &[Rect], area: Rect, color: Color) -> Pixels {
    let mut out = Pixels::with_size(area.width as u32, area.height as u32);
    let part = |value: u8, share: u8| ((u32::from(value) * u32::from(share) + 127) / 255) as u8;
    let alpha = color.alpha();
    let mark = [color.red(), color.green(), color.blue(), 255].map(|c| part(c, alpha));
    let (pixels, _) = out.bytes_mut().as_chunks_mut::<4>();
    for m in marks {
        let (left, top) = ((m.x - area.x) as usize, (m.y - area.y) as usize);
        let rows = pixels.chunks_exact_mut(area.width as usize);
        for row in rows.skip(top).take(m.height as usize) {
            for pixel in &mut row[left..left + m.width as usize] {
                *pixel = match *pixel {
                    [0, 0, 0, 0] => mark,
                    below => std::array::from_fn(|i| mark[i] + part(below[i], 255 - alpha)),
                };
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, LazyLock};

    use blatt_render::Size;
    use blatt_view::Layout;
    use slint::Model;

    use super::*;
    use crate::page_map::tests::unchanged;
    use crate::search::{Anchor, PageResult, Search};
    use crate::selection::MarkedPages;

    const YELLOW: Color = Color::from_argb_u8(0x59, 0xff, 0xdc, 0);

    /// Pages that nobody has turned.
    static AS_OPENED: LazyLock<Pages> = LazyLock::new(Pages::default);

    fn share(r: &blatt_text::Rect, page: &PageSlot) -> Area {
        super::share(r, page, Turn::default())
    }

    fn on_pixels(r: &blatt_text::Rect, page: &PageSlot) -> Rect {
        super::on_pixels(r, page, Turn::default())
    }

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> blatt_text::Rect {
        blatt_text::Rect { x0, y0, x1, y1 }
    }

    /// A finished search with these matches on each page, the first one being current.
    fn search(pages: &[&[blatt_text::Rect]]) -> Search {
        let map = Arc::new(unchanged(pages.len() as u32));
        let mut out = Search::new(1, map, Anchor::default());
        for (page, matches) in pages.iter().enumerate() {
            let result = PageResult {
                matches: matches.iter().map(|&r| [r]).collect(),
                has_text: true,
                is_garbled: false,
            };
            out.add(page as u32, result);
        }
        out.settle();
        out
    }

    /// Pages of `width` × `height` points at `scale`, one below the other without a gap.
    fn pages_at(scale: f32, count: usize, width: f32, height: f32) -> Vec<PageSlot> {
        let sizes = vec![Size { width, height }; count];
        Layout::new(&sizes, scale, 0.0).pages().to_vec()
    }

    /// The same with pixels as large as points.
    fn pages(count: usize, width: f32, height: f32) -> Vec<PageSlot> {
        pages_at(1.0, count, width, height)
    }

    fn scene(pages: &[PageSlot], viewport: Rect, scale: f32) -> Scene<'_> {
        Scene {
            pages,
            viewport,
            scale,
            origin: Point::default(),
            turned: &AS_OPENED,
        }
    }

    /// Lays `strips` over a document in one color and returns its red, green and blue.
    fn picture(strips: &Strips, width: usize, height: usize, paper: u8) -> Vec<[u8; 3]> {
        let mut out = vec![[paper; 3]; width * height];
        for (image, area) in strips.image_model.iter().zip(strips.area_model.iter()) {
            let Some(image) = image.to_rgba8_premultiplied() else {
                continue;
            };
            assert_eq!(f64::from(image.width()), f64::from(area.width));
            assert_eq!(f64::from(image.height()), f64::from(area.height));
            for (i, p) in image.as_slice().iter().enumerate() {
                let (x, y) = (i % image.width() as usize, i / image.width() as usize);
                let below = &mut out[(y + area.y as usize) * width + x + area.x as usize];
                for (c, part) in below.iter_mut().zip([p.r, p.g, p.b]) {
                    let shines_through = f32::from(*c) * f32::from(255 - p.a) / 255.0;
                    *c = (f32::from(part) + shines_through).round() as u8;
                }
            }
        }
        out
    }

    /// The same made of elements, each laid on by itself.
    fn elements(search: &Search, page: &PageSlot, paper: u8) -> Vec<[u8; 3]> {
        let (width, height) = (page.rect.width as usize, page.rect.height as usize);
        let mut out = vec![[paper; 3]; width * height];
        let matches = search.matches(page.index).unwrap();
        for r in matches.rects().iter().skip(1) {
            // As in `Hit`, which only knows the shares.
            let r = share(r, page);
            let edges = |start: f32, length: f32, pixels: f64| {
                let (start, length) = (f64::from(start), f64::from(length));
                [start, start + length].map(|share| f64::from(((share * pixels) as f32).round()))
            };
            let [left, right] = edges(r.x, r.width, page.rect.width);
            let [top, bottom] = edges(r.y, r.height, page.rect.height);
            for (i, below) in out.iter_mut().enumerate() {
                let (x, y) = ((i % width) as f64, (i / width) as f64);
                if x >= left && x < right && y >= top && y < bottom {
                    let alpha = f32::from(YELLOW.alpha()) / 255.0;
                    let color = [YELLOW.red(), YELLOW.green(), YELLOW.blue()];
                    for (c, over) in below.iter_mut().zip(color) {
                        let mixed = f32::from(*c) * (1.0 - alpha) + f32::from(over) * alpha;
                        *c = mixed.round() as u8;
                    }
                }
            }
        }
        out
    }

    #[test]
    fn strips_look_like_elements() {
        // Lines closer than their height, letters that overlap and some past every edge.
        let mut marks = vec![rect(0.0, 0.0, 1.0, 1.0)];
        for line in 0..20 {
            for letter in 0..12 {
                let (x, y) = (letter as f32 * 7.3 - 4.0, line as f32 * 11.7 - 3.0);
                marks.push(rect(x, y, x + 7.9, y + 13.1));
            }
        }
        let search = search(&[&marks]);
        for scale in [1.0_f32, 1.25, 1.5, 2.037, 3.3] {
            let pages = pages_at(scale, 1, 80.0, 225.0);
            let mut strips = Strips::new();
            let scene = scene(&pages, pages[0].rect, scale);
            strips.show(&scene, &pages, &search, YELLOW);
            let (width, height) = (pages[0].rect.width as usize, pages[0].rect.height as usize);
            for paper in [0, 100, 255] {
                let shown = picture(&strips, width, height, paper);
                let expected = elements(&search, &pages[0], paper);
                let mut marked = 0;
                for (i, (a, b)) in shown.iter().zip(&expected).enumerate() {
                    let (x, y) = (i % width, i / width);
                    assert!(
                        a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1),
                        "{a:?} instead of {b:?} at {x}, {y}, scale {scale}, paper {paper}"
                    );
                    marked += usize::from(*a != [paper; 3]);
                }
                assert!(marked > width * height / 2);
            }
        }
    }

    #[test]
    fn highlights_get_the_same_edges_as_elements() {
        let page = |scale| pages_at(scale, 1, 64.0, 128.0)[0];
        let r = rect(0.5, 1.0, 1.5, 2.2);
        assert_eq!(on_pixels(&r, &page(1.0)), Rect::new(1.0, 1.0, 1.0, 1.0));
        assert_eq!(on_pixels(&r, &page(3.0)), Rect::new(2.0, 3.0, 3.0, 4.0));
        // Neighbors share an edge.
        let (a, b) = (rect(0.3, 0.0, 7.77, 9.0), rect(7.77, 0.0, 12.0, 9.0));
        for scale in [0.4166_f32, 1.1, 1.875, 2.7] {
            let page = page(scale);
            assert_eq!(on_pixels(&a, &page).right(), on_pixels(&b, &page).x);
        }
    }

    #[test]
    fn highlights_turn_with_their_page() {
        use blatt_doc::{History, RotatePages, Rotation};

        // Near the upper left corner of a page of 60 × 100 points, wider than high.
        let search = search(&[&[rect(0.0, 0.0, 9.0, 9.0), rect(10.0, 5.0, 40.0, 15.0)]]);
        let expected = [
            (
                Rotation::R90,
                (100.0, 60.0),
                Rect::new(85.0, 10.0, 10.0, 30.0),
            ),
            (
                Rotation::R180,
                (60.0, 100.0),
                Rect::new(20.0, 85.0, 30.0, 10.0),
            ),
            (
                Rotation::R270,
                (100.0, 60.0),
                Rect::new(5.0, 20.0, 10.0, 30.0),
            ),
        ];
        for (rotation, (width, height), area) in expected {
            let mut history = History::new(Pages::from_count(1));
            history.execute(Box::new(RotatePages::new([0], rotation)));
            let pages = pages(1, width, height);
            let scene = Scene {
                turned: history.state(),
                ..scene(&pages, pages[0].rect, 1.0)
            };
            let mut strips = Strips::new();
            assert_eq!(strips.show(&scene, &pages, &search, YELLOW), 1);
            assert_eq!(strips.areas, [area], "{rotation:?}");
        }
    }

    #[test]
    fn halves_of_pixels_are_rounded_as_slint_does() {
        // 425.8 points down at 2.5 pixels each are 1064.5 pixels, and a little less with 64 bits.
        let page = pages_at(2.5, 1, 595.0, 842.0)[0];
        let line = on_pixels(&rect(90.0, 425.8, 289.0, 439.8), &page);
        assert_eq!((line.y, line.height), (1065.0, 35.0));
    }

    #[test]
    fn highlights_stay_on_the_text_of_stretched_pages() {
        let (width, height) = (595.276, 841.89);
        for scale in (1..400).map(|i| i as f32 * 0.013) {
            let page = pages_at(scale, 1, width, height)[0];
            // The last letter of a page is where the stretch adds up.
            let mark = on_pixels(&rect(590.0, 830.0, width, height), &page);
            assert_eq!(
                (mark.right(), mark.bottom()),
                (page.rect.width, page.rect.height)
            );
            let start = (590.0 * page.scale_x, 830.0 * page.scale_y);
            assert!((mark.x - start.0).abs() < 0.501 && (mark.y - start.1).abs() < 0.501);
        }
    }

    #[test]
    fn overlaps_are_darker_and_the_rest_is_transparent() {
        let marks = [Rect::new(5.0, 7.0, 2.0, 1.0), Rect::new(6.0, 7.0, 3.0, 1.0)];
        let mut pixels = paint(&marks, Rect::new(5.0, 7.0, 4.0, 2.0), YELLOW);
        let (pixels, _) = pixels.bytes_mut().as_chunks::<4>();
        let once = [89, 77, 0, 89];
        assert_eq!(pixels[..4], [once, [147, 127, 0, 147], once, once]);
        assert_eq!(pixels[4..], [[0; 4]; 4]);
    }

    #[test]
    fn nothing_is_painted_past_the_page_or_outside_the_view() {
        let marks = [
            rect(0.0, 0.0, 1.0, 1.0),
            rect(90.0, 950.0, 300.0, 1100.0),
            rect(-20.0, 700.0, 5.0, 710.0),
            rect(0.0, 100.0, 10.0, 110.0),
        ];
        let search = search(&[&marks]);
        let pages = pages(1, 100.0, 1000.0);
        let mut strips = Strips::new();
        // The strips 2 and 3 reach from 512 to 1000.
        let view = Rect::new(-50.0, 600.0, 500.0, 900.0);
        assert_eq!(
            strips.show(&scene(&pages, view, 1.0), &pages, &search, YELLOW),
            2
        );
        let painted = [
            Rect::new(0.0, 700.0, 5.0, 10.0),
            Rect::new(90.0, 950.0, 10.0, 50.0),
        ];
        assert_eq!(strips.areas, painted);
    }

    #[test]
    fn only_what_changes_is_painted_anew() {
        let marks: Vec<_> = (0..100)
            .map(|i| rect(0.0, i as f32 * 10.0, 50.0, i as f32 * 10.0 + 8.0))
            .collect();
        let mut search = search(&[&marks, &marks]);
        let slots = pages(2, 100.0, 1024.0);
        let mut strips = Strips::new();
        let mut show = |search: &Search, y: f64, scale: f32, color: Color| {
            let view = Rect::new(0.0, y, 100.0, 512.0);
            strips.show(&scene(&slots, view, scale), &slots, search, color)
        };
        assert_eq!(show(&search, 0.0, 1.0, YELLOW), 2);
        assert_eq!(show(&search, 0.0, 1.0, YELLOW), 0);
        assert_eq!(show(&search, 100.0, 1.0, YELLOW), 1, "scrolled");
        assert_eq!(show(&search, 0.0, 1.0, YELLOW), 0, "scrolled back");

        search.step(1);
        search.settle();
        assert_eq!(show(&search, 0.0, 1.0, YELLOW), 1, "within a strip");
        search.step(30);
        search.settle();
        assert_eq!(show(&search, 0.0, 1.0, YELLOW), 2, "to another strip");
        search.step(100);
        search.settle();
        assert_eq!(show(&search, 0.0, 1.0, YELLOW), 1, "to another page");

        assert_eq!(show(&search, 0.0, 1.1, YELLOW), 2, "zoomed");
        let other = Color::from_argb_u8(1, 2, 3, 4);
        assert_eq!(show(&search, 0.0, 1.1, other), 2, "in another color");
    }

    #[test]
    fn the_current_match_is_left_out_of_every_strip_it_touches() {
        let across = rect(0.0, 250.0, 10.0, 260.0);
        let search = search(&[&[across, rect(20.0, 250.0, 30.0, 260.0)]]);
        let pages = pages(1, 100.0, 512.0);
        let mut strips = Strips::new();
        let scene = scene(&pages, pages[0].rect, 1.0);
        strips.show(&scene, &pages, &search, YELLOW);
        let other = [
            Rect::new(20.0, 250.0, 10.0, 6.0),
            Rect::new(20.0, 256.0, 10.0, 4.0),
        ];
        assert_eq!(strips.areas, other);
    }

    #[test]
    fn a_new_origin_moves_without_painting() {
        let search = search(&[&[rect(0.0, 0.0, 1.0, 1.0), rect(10.0, 20.0, 30.0, 40.0)]]);
        let pages = pages(1, 100.0, 100.0);
        let mut strips = Strips::new();
        let mut scene = scene(&pages, pages[0].rect, 1.0);
        strips.show(&scene, &pages, &search, YELLOW);
        scene.origin = Point::new(3.0, 5.0);
        assert_eq!(strips.show(&scene, &pages, &search, YELLOW), 0);
        let area = strips.area_model.row_data(0).unwrap();
        assert_eq!((area.x, area.y), (7.0, 15.0));
    }

    #[test]
    fn dense_pages_are_painted_and_huge_ones_are_not() {
        let page = |width: f64, height: f64| pages(1, width as f32, height as f32)[0];
        // A letter page with the matches of “e” in dense text, at several zooms.
        let letter = |zoom: f64| page((1020.0 * zoom).ceil(), (1320.0 * zoom).ceil());
        for zoom in [0.1, 0.25, 0.5, 1.0, 2.0] {
            assert!(pays_off::<Search>(&letter(zoom), 1500), "{zoom}");
        }
        assert!(!pays_off::<Search>(&letter(3.0), 1500));
        // A few matches need no image unless the page is tiny.
        assert!(!pays_off::<Search>(&letter(0.5), 50));
        assert!(!pays_off::<Search>(&letter(1.0), 300));
        assert!(pays_off::<Search>(&letter(0.1), 50));
        assert!(!pays_off::<Search>(&letter(1.0), 0));
        // Lines of selected text are painted much earlier, but a few of them never.
        assert!(pays_off::<MarkedPages>(&letter(1.0), 60));
        assert!(!pays_off::<MarkedPages>(&letter(1.0), 10));
        // However many there are, the memory has a limit.
        assert!(!pays_off::<Search>(&page(4000.0, 4000.0), 1_000_000));
    }
}
