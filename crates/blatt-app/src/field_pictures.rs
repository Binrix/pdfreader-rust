//! Draws the field that somebody is filling in, on a thread of its own.
//!
//! The changed file is only worked out once they are done, and a large page takes its time to be
//! drawn. So the field is drawn alone, with every letter, and the window lays that picture over the
//! page. It looks the same as the page does later: the renderer and the letters are the same, and so
//! is what is below them.

use std::sync::Arc;
use std::thread;

use blatt_pdf::{Changes, FieldValue, Original, PdfFile, Sheet};
use blatt_render::{Size, TileGrid};
use blatt_render_hayro::draw_part;
use blatt_view::PixelBuffer;

use crate::document::{Message, Outbox};
use crate::edits::changed_file;
use crate::fields::Spot;
use crate::pixels::Pixels;
use crate::requests::Requests;

/// Where a field is shown, and how large.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub spot: Spot,
    /// The page of the window, and its size there in points.
    pub page: u32,
    pub size: Size,
    /// How far the user has turned it.
    pub quarter_turns: u8,
    /// Pixels per point.
    pub scale: f32,
    /// What the picture shows, in pixels of the page: x, y, width and height.
    pub area: [u32; 4],
    /// The number of the last edit. Something else can be below the field after the next one.
    pub edit: u64,
}

impl Target {
    /// Returns the pixels that an area of a page covers, which is given by its sides in points as the
    /// window shows the page. The border of a field can reach a little beyond it.
    pub fn pixels(size: Size, scale: f32, [left, top, right, bottom]: [f32; 4]) -> [u32; 4] {
        let grid = TileGrid::whole_page(size, scale);
        let span = |from: f32, to: f32, scale: f64, most: u32| {
            let from = (f64::from(from) * scale).floor() - 1.0;
            let to = (f64::from(to) * scale).ceil() + 1.0;
            let within = |at: f64| at.clamp(0.0, f64::from(most)) as u32;
            (within(from), within(to) - within(from))
        };
        let (x, width) = span(left, right, grid.scale_x, grid.width_px);
        let (y, height) = span(top, bottom, grid.scale_y, grid.height_px);
        [x, y, width, height]
    }
}

/// A picture of a field.
#[derive(Debug, Clone)]
pub struct Picture {
    pub target: Target,
    /// What is below the field shines through, unless they show that as well.
    pub pixels: Pixels,
}

impl Picture {
    /// Returns whether there are pixels of the page in `tile` that the picture covers.
    pub fn touches(&self, [tile_x, tile_y, tile_width, tile_height]: [u32; 4]) -> bool {
        let [x, y, width, height] = self.target.area;
        let is_across = x < tile_x + tile_width && tile_x < x + width;
        is_across && y < tile_y + tile_height && tile_y < y + height
    }

    /// Lays the picture over pixels of its page, of which `tile` tells where they are: x, y, width and
    /// height. Returns whether any of them have changed.
    pub fn paint(&self, tile: [u32; 4], pixels: &mut [u8]) -> bool {
        let [x, y, width, height] = self.target.area;
        let [tile_x, tile_y, tile_width, tile_height] = tile;
        let (left, right) = (x.max(tile_x), (x + width).min(tile_x + tile_width));
        let (top, bottom) = (y.max(tile_y), (y + height).min(tile_y + tile_height));
        if left >= right || top >= bottom {
            return false;
        }
        let own = self.pixels.bytes();
        for row in top..bottom {
            let place = |x0: u32, y0: u32, width: u32| {
                let start = ((row - y0) as usize * width as usize + (left - x0) as usize) * 4;
                start..start + (right - left) as usize * 4
            };
            let (from, to) = (
                &own[place(x, y, width)],
                &mut pixels[place(tile_x, tile_y, tile_width)],
            );
            lay_over(from, to);
        }
        true
    }
}

/// Lays pixels with premultiplied alpha over others.
fn lay_over(upper: &[u8], lower: &mut [u8]) {
    for (upper, lower) in upper
        .as_chunks::<4>()
        .0
        .iter()
        .zip(lower.as_chunks_mut::<4>().0)
    {
        let rest = 255 - u32::from(upper[3]);
        for (upper, lower) in upper.iter().zip(lower) {
            let below = (u32::from(*lower) * rest + 127) / 255;
            *lower = upper.saturating_add(below as u8);
        }
    }
}

/// What to draw.
#[derive(Clone)]
pub struct Wanted {
    /// Counts them; the window only wants the last one.
    pub number: u64,
    pub target: Target,
    pub value: FieldValue,
    /// How far the text has been scrolled.
    pub moved: [f32; 2],
    /// The document without the field, if there is anything of that to cover.
    pub without: Option<Arc<Changes>>,
}

// No two of them share a number.
impl PartialEq for Wanted {
    fn eq(&self, other: &Self) -> bool {
        self.number == other.number
    }
}

/// The thread that draws fields; dropping this ends it.
pub struct FieldPainter(Arc<Requests<Wanted>>);

impl FieldPainter {
    /// Starts drawing fields of the `original`, which is opened as number `generation`. Pictures
    /// come as [`Message::FieldDrawn`]. Without the thread there are none, and what somebody writes
    /// can only be seen once they are done.
    pub fn new(original: Arc<Original>, generation: u64, outbox: Outbox) -> Self {
        let requests = Arc::new(Requests::default());
        let wanted = Arc::clone(&requests);
        let _ = thread::Builder::new().name("field".into()).spawn(move || {
            let mut studio = Studio::new(original);
            while let Some(wanted) = requests.next(None) {
                let picture = studio.draw(&wanted);
                requests.arrived(|other| *other == wanted);
                let news = Message::FieldDrawn {
                    generation,
                    number: wanted.number,
                    picture,
                };
                if !outbox.send(news) {
                    return;
                }
            }
        });
        Self(wanted)
    }

    /// Asks for a picture, and for no other one any more.
    pub fn want(&self, wanted: Wanted) {
        self.0.replace(&[wanted]);
    }
}

impl Drop for FieldPainter {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// What can be used again for the next picture.
struct Studio {
    original: Arc<Original>,
    sheet: Option<(u8, Sheet)>,
    /// What is below the field.
    paper: Option<(Target, Vec<u8>)>,
}

impl Studio {
    fn new(original: Arc<Original>) -> Self {
        Self {
            original,
            sheet: None,
            paper: None,
        }
    }

    fn draw(&mut self, wanted: &Wanted) -> Option<Picture> {
        let Target {
            spot,
            quarter_turns,
            scale,
            area,
            ..
        } = wanted.target;
        let place = (spot.field, spot.widget as usize);
        let is_known =
            |(turns, sheet): &(u8, Sheet)| *turns == quarter_turns && sheet.place() == place;
        if !self.sheet.as_ref().is_some_and(is_known) {
            let sheet = self.original.sheet(place.0, place.1, quarter_turns).ok()?;
            self.sheet = Some((quarter_turns, sheet));
        }
        let (_, sheet) = self.sheet.as_ref()?;
        let file = PdfFile::new(sheet.file(&wanted.value, wanted.moved)?);
        let drawn = draw_part(&file, 0, scale, area, false).ok()?;
        let paper = wanted
            .without
            .as_ref()
            .and_then(|without| self.paper(&wanted.target, without));
        let mut pixels = Pixels::with_size(area[2], area[3]);
        let bytes = pixels.bytes_mut();
        match paper {
            Some(paper) => {
                bytes.copy_from_slice(paper);
                lay_over(&drawn, bytes);
            }
            None => bytes.copy_from_slice(&drawn),
        }
        Some(Picture {
            target: wanted.target.clone(),
            pixels,
        })
    }

    /// Returns what the page looks like without the field.
    fn paper(&mut self, target: &Target, without: &Changes) -> Option<&[u8]> {
        if !self
            .paper
            .as_ref()
            .is_some_and(|(known, _)| known == target)
        {
            let file = changed_file(&self.original, without).ok()?;
            let paper = draw_part(&file, target.page, target.scale, target.area, true).ok()?;
            self.paper = Some((target.clone(), paper));
        }
        self.paper.as_ref().map(|(_, paper)| &paper[..])
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::Renderer;
    use blatt_render_hayro::HayroRenderer;
    use blatt_testkit::backend::{pixel, render, whole_page};
    use blatt_testkit::form::{place, sample};

    use super::*;

    const SIZE: Size = Size {
        width: 300.0,
        height: 400.0,
    };

    fn target(field: u32, scale: f32, area: [f32; 4]) -> Target {
        Target {
            spot: Spot { field, widget: 0 },
            page: 0,
            size: SIZE,
            quarter_turns: 0,
            scale,
            area: Target::pixels(SIZE, scale, area),
            edit: 0,
        }
    }

    #[test]
    fn a_picture_looks_like_the_page_later() {
        let original = Arc::new(Original::open(&PdfFile::new(sample())).unwrap());
        let mut studio = Studio::new(Arc::clone(&original));
        for (field, value, scale) in [
            (place::NAME, FieldValue::text("Another name"), 1.0),
            (place::NAME, FieldValue::text(""), 1.37),
            (place::NOTES, FieldValue::text("Two\nlines"), 2.0),
            (place::CODE, FieldValue::text("123"), 1.5),
        ] {
            let mut changes = Changes::none(2);
            changes.hidden_fields = [field].into();
            let bounds = original.form().field(field).unwrap().widgets[0]
                .area
                .bounds();
            let picture = studio.draw(&Wanted {
                number: 1,
                target: target(field, scale, bounds),
                value: value.clone(),
                moved: [0.0; 2],
                without: Some(Arc::new(changes)),
            });
            let picture = picture.unwrap();

            let mut changes = Changes::none(2);
            changes.fields.insert(field, value);
            let file = PdfFile::new(original.append(&changes).unwrap());
            let renderer = HayroRenderer::new();
            let page = render(
                &renderer,
                &renderer.open(&file).unwrap(),
                &whole_page(scale),
            );
            let [left, top, width, _] = picture.target.area;
            for (i, found) in picture.pixels.bytes().as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (left + i as u32 % width, top + i as u32 / width);
                let expected = pixel(&page, x, y);
                let differences = found.iter().zip(expected).map(|(a, b)| a.abs_diff(b));
                assert!(
                    differences.max() <= Some(1),
                    "{field} ({x}, {y}): {found:?} {expected:?}"
                );
            }
            // Painted onto a tile that has the field as it was, it is there as well.
            let old = render(
                &renderer,
                &renderer.open(original.file()).unwrap(),
                &whole_page(scale),
            );
            let mut pixels = old.rgba.clone();
            assert!(picture.paint([0, 0, old.width, old.height], &mut pixels));
            let differences = pixels.iter().zip(&page.rgba).map(|(a, b)| a.abs_diff(*b));
            assert!(differences.max() <= Some(1));
            assert!(!picture.paint([0, 0, 5, 5], &mut pixels));
        }
    }

    #[test]
    fn pictures_stay_on_their_page() {
        let all = Target::pixels(SIZE, 1.0, [-20.0, 390.0, 400.0, 500.0]);
        assert_eq!(all, [0, 389, 300, 11]);
        assert_eq!(
            Target::pixels(SIZE, 2.0, [10.0, 10.0, 20.0, 20.0]),
            [19, 19, 22, 22]
        );
    }
}
