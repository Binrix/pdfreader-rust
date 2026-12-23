//! Tells which pages are worth recording.
//!
//! hayro decodes a whole image for every tile that shows a part of it. A
//! recording of several tiles decodes it once, but has to take in everything
//! else on these tiles as well. What prevails can be counted before anything is
//! drawn, so the answer does not depend on how fast or busy the machine is.

use std::collections::HashSet;

use blatt_render::TileGrid;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::content::TypedIter;
use hayro::hayro_syntax::content::ops::TypedInstruction;
use hayro::hayro_syntax::object::dict::keys::{
    HEIGHT, MATRIX, RESOURCES, SMASK, SUBTYPE, WIDTH, XOBJECT,
};
use hayro::hayro_syntax::object::{Dict, Name, ObjectIdentifier, Stream};
use hayro::hayro_syntax::page::{Page, Resources};
use hayro::kurbo::{Affine, Rect};

use crate::area::Area;

/// Pixels of an image worth looking for: as many as a tile of the viewer has.
///
/// Decoding a smaller one takes about as long as drawing a tile, or less.
const LARGE: f64 = 1024.0 * 1024.0;

/// How much more than the tile alone a recording may cost, as a share.
///
/// It is made for the first tile that needs it, and that tile should not have
/// to wait. It also limits the loss if no other tile follows.
const MAX_EXTRA: f64 = 0.25;

/// How far a recording reaches beyond its first tile, in tiles.
///
/// The viewer begins in the middle of the view and prepares one more view in
/// each direction. More than that would only delay the first tile.
const REACH: u32 = 4;

/// Image pixels that take as long to decode as a path takes to record and to
/// skip again in every tile. Measured with small paths and the fastest codecs.
const PIXELS_PER_PATH: f64 = 1000.0;

/// Image pixels that take as long to decode as one pixel of a soft mask takes to draw.
const PIXELS_PER_MASKED: f64 = 2.0;

/// Most memory the images of one recording may take, in bytes.
///
/// hayro needs as much for every single tile, but gives it back at once.
const MAX_BYTES: f64 = 512.0 * 1024.0 * 1024.0;

/// Objects of a page to look at one by one.
const MANY: usize = 100;

/// Depth up to which forms inside of forms are followed.
const MAX_DEPTH: u32 = 8;

/// What takes time on a page, as far as it matters for a recording.
#[derive(Debug, Default)]
pub struct Contents {
    images: Vec<PlacedImage>,
    paths: u32,
    /// Soft masks set by the graphics state. hayro draws each at the size of the
    /// whole target, no matter how little of it is in use.
    masks: u32,
}

#[derive(Debug)]
struct PlacedImage {
    /// Bounding box on the page in points, from the top-left corner.
    rect: Rect,
    /// Pixels to decode, including those of a soft mask.
    pixels: f64,
}

impl Contents {
    /// Looks through the content of `page`; empty if it has no large image.
    pub fn of(page: &Page<'_>) -> Self {
        let mut contents = Self::default();
        let resources = page.resources();
        // Reading the content of a long page of text takes a millisecond, this nothing.
        if has_large_image(&resources.x_objects, &mut HashSet::new()) {
            let transform = page.initial_transform(true).to_kurbo();
            contents.follow(page.typed_operations(), resources, transform, 0);
        }
        contents
    }

    /// Returns the part of the page around `tile` to record, if that pays off.
    ///
    /// It reaches as far as the largest image under the tile.
    pub fn area_to_record(&self, grid: &TileGrid, tile: &Area) -> Option<Area> {
        let image = self
            .images_in(grid, tile)
            .filter(|image| image.pixels >= LARGE)
            .max_by(|a, b| a.pixels.total_cmp(&b.pixels))?;
        let area = tile.widened(image.on(grid), REACH, grid)?;
        if area == *tile || self.bytes(grid, &area) > MAX_BYTES {
            return None;
        }
        let alone: f64 = self.images_in(grid, tile).map(|image| image.pixels).sum();
        let together: f64 = self.images_in(grid, &area).map(|image| image.pixels).sum();
        let masks =
            f64::from(self.masks) * (area.rect().area() - tile.rect().area()) * PIXELS_PER_MASKED;
        let paths = f64::from(self.paths) * PIXELS_PER_PATH;
        (together - alone + masks + paths <= alone * MAX_EXTRA).then_some(area)
    }

    /// Returns the memory for the images of a recording of `area`.
    fn bytes(&self, grid: &TileGrid, area: &Area) -> f64 {
        // hayro keeps whole images, but none larger than it is drawn.
        self.images_in(grid, area)
            .map(|image| 4.0 * image.pixels.min(image.on(grid).area()))
            .sum()
    }

    /// Lists the images that reach into `area`.
    fn images_in(&self, grid: &TileGrid, area: &Area) -> impl Iterator<Item = &PlacedImage> {
        let area = area.rect();
        self.images
            .iter()
            .filter(move |image| image.on(grid).overlaps(area))
    }

    /// Reads the content of a page or a form that is drawn with `transform`.
    fn follow(
        &mut self,
        mut operations: TypedIter<'_>,
        resources: &Resources<'_>,
        mut transform: Affine,
        depth: u32,
    ) {
        use TypedInstruction as Op;

        let mut saved = Vec::new();
        while let Some(operation) = operations.next() {
            match operation {
                Op::SaveState(_) => saved.push(transform),
                Op::RestoreState(_) => transform = saved.pop().unwrap_or(transform),
                Op::Transform(t) => {
                    let numbers = [t.0, t.1, t.2, t.3, t.4, t.5];
                    transform *= Affine::new(numbers.map(|n| n.as_f64()));
                }
                Op::SetGraphicsState(name) => {
                    let state = resources.get_ext_g_state(name.0);
                    let mask = state.and_then(|state| state.get::<Dict<'_>>(SMASK));
                    self.masks += u32::from(mask.is_some());
                }
                Op::XObject(name) => {
                    if let Some(object) = resources.get_x_object(name.0) {
                        self.add(&object, resources, transform, depth);
                    }
                }
                Op::StrokePath(_)
                | Op::CloseAndStrokePath(_)
                | Op::FillPathNonZero(_)
                | Op::FillPathNonZeroCompatibility(_)
                | Op::FillPathEvenOdd(_)
                | Op::FillAndStrokeNonZero(_)
                | Op::FillAndStrokeEvenOdd(_)
                | Op::CloseFillAndStrokeNonZero(_)
                | Op::CloseFillAndStrokeEvenOdd(_) => self.paths += 1,
                _ => {}
            }
        }
    }

    /// Adds an image, or what a form draws.
    fn add(&mut self, object: &Stream<'_>, outer: &Resources<'_>, transform: Affine, depth: u32) {
        let dict = object.dict();
        if is_image(dict) {
            self.images.push(PlacedImage {
                // An image fills the unit square.
                rect: transform.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0)),
                pixels: pixels(dict),
            });
        } else if depth < MAX_DEPTH
            && let Ok(content) = object.decoded_data()
        {
            let matrix = dict.get::<[f64; 6]>(MATRIX).map(Affine::new);
            let own = dict.get::<Dict<'_>>(RESOURCES).map(Resources::new);
            self.follow(
                TypedIter::new(&content),
                own.as_ref().unwrap_or(outer),
                transform * matrix.unwrap_or_default(),
                depth + 1,
            );
        }
    }
}

impl PlacedImage {
    /// Returns the bounding box in pixels of `grid`.
    fn on(&self, grid: &TileGrid) -> Rect {
        Affine::scale_non_uniform(grid.scale_x, grid.scale_y).transform_rect_bbox(self.rect)
    }
}

/// Returns whether `objects`, or any form among them, may include a large image.
///
/// `seen` holds the objects already looked at, because forms may refer to each other.
fn has_large_image(objects: &Dict<'_>, seen: &mut HashSet<ObjectIdentifier>) -> bool {
    if objects.len() > MANY {
        // Some files list the images of all pages on every page. The content tells
        // which of them are in use, and reading it is faster then.
        return true;
    }
    objects.keys().any(|name| {
        let Some(object) = objects.get::<Stream<'_>>(&*name) else {
            return false;
        };
        let dict = object.dict();
        if is_image(dict) {
            return pixels(dict) >= LARGE;
        }
        // Streams are always objects of their own.
        dict.obj_id().is_some_and(|id| seen.insert(id))
            && dict
                .get::<Dict<'_>>(RESOURCES)
                .and_then(|resources| resources.get::<Dict<'_>>(XOBJECT))
                .is_some_and(|objects| has_large_image(&objects, seen))
    })
}

fn is_image(dict: &Dict<'_>) -> bool {
    dict.get::<Name<'_>>(SUBTYPE).as_deref() == Some(b"Image")
}

/// Returns the pixels of an image together with those of its soft mask.
fn pixels(image: &Dict<'_>) -> f64 {
    let own = |dict: &Dict<'_>| {
        let side = |key| dict.get::<u32>(key).map_or(0.0, f64::from);
        side(WIDTH) * side(HEIGHT)
    };
    own(image)
        + image
            .get::<Stream<'_>>(SMASK)
            .map_or(0.0, |mask| own(mask.dict()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use blatt_render::Size;
    use blatt_testkit::pdf::{FULL_PAGE, a4, a4_with_image};
    use hayro::hayro_syntax::Pdf;

    use super::*;

    /// Two million pixels.
    const PHOTO: (u32, u32) = (1200, 1700);

    /// Returns what each tile of the first page would record, row by row, and the
    /// grid; tiles have 1,024 pixels.
    fn recorded(data: Arc<[u8]>, scale: f32) -> (Vec<Option<Area>>, TileGrid) {
        let pdf = Pdf::new(Arc::new(data)).unwrap();
        let page = &pdf.pages()[0];
        let (width, height) = page.render_dimensions();
        let grid = TileGrid::with_edge(Size { width, height }, scale, 1024);
        let contents = Contents::of(page);
        let tiles = (0..grid.rows).flat_map(|row| (0..grid.cols).map(move |col| (col, row)));
        let areas = tiles.map(|(col, row)| {
            let tile = Area::of_tile(&grid, col, row).unwrap();
            contents.area_to_record(&grid, &tile)
        });
        (areas.collect(), grid)
    }

    fn assert_nothing_recorded(data: Arc<[u8]>, scale: f32) {
        let (areas, _) = recorded(data, scale);
        assert!(areas.iter().all(Option::is_none), "{areas:?}");
    }

    fn whole(grid: &TileGrid) -> Area {
        Area {
            x: 0,
            y: 0,
            width: grid.width_px as u16,
            height: grid.height_px as u16,
        }
    }

    #[test]
    fn a_large_image_is_recorded_as_a_whole() {
        for extra in ["", "/Rotate 90", "/CropBox [40 30 500 800]"] {
            let (areas, grid) = recorded(a4_with_image(extra, FULL_PAGE, PHOTO, ""), 2.5);
            assert!(areas.len() > 3);
            let whole = whole(&grid);
            assert!(areas.iter().all(|&a| a == Some(whole)), "{extra}");
        }
    }

    #[test]
    fn only_tiles_with_the_image_are_recorded() {
        // The lower half of the page, or the left one if it is turned.
        let half = "q 595 0 0 400 0 0 cm /I Do Q";
        let (areas, grid) = recorded(a4_with_image("", half, PHOTO, ""), 5.0);
        assert_eq!((grid.cols, grid.rows), (3, 5));
        let below = Area {
            y: 2048,
            height: 4210 - 2048,
            ..whole(&grid)
        };
        let expected = |tile| (tile >= 2 * 3).then_some(below);
        assert!((0..15).all(|tile| areas[tile] == expected(tile)));

        let (areas, grid) = recorded(a4_with_image("/Rotate 90", half, PHOTO, ""), 5.0);
        assert_eq!((grid.cols, grid.rows), (5, 3));
        let left = Area {
            width: 2048,
            ..whole(&grid)
        };
        let expected = |tile| (tile % 5 < 2).then_some(left);
        assert!((0..15).all(|tile| areas[tile] == expected(tile)));
    }

    #[test]
    fn images_in_forms_count_as_well() {
        // The form halves everything, so the image fills the lower left quarter.
        let data = a4_with_image("", "/X Do", PHOTO, FULL_PAGE);
        let (areas, grid) = recorded(data, 5.0);
        let quarter = Area {
            y: 2048,
            width: 2048,
            height: 4210 - 2048,
            ..whole(&grid)
        };
        let expected = |i: usize| (i % 3 < 2 && i / 3 >= 2).then_some(quarter);
        assert!((0..15).all(|tile| areas[tile] == expected(tile)));

        let nested_in_itself = a4_with_image("", "/X Do", PHOTO, "/X Do /I Do");
        assert_nothing_recorded(nested_in_itself, 0.5);
    }

    #[test]
    fn pages_without_a_large_image_are_not_recorded() {
        let text = "BT /F 14 Tf 50 700 Td (Only text) Tj ET ".repeat(500);
        assert_nothing_recorded(a4("", &text), 2.5);
        assert_nothing_recorded(a4("", &"9 9 m 400 300 l S ".repeat(500)), 2.5);
        assert_nothing_recorded(a4_with_image("", FULL_PAGE, (1000, 1000), ""), 2.5);
        // Large, but not on the page.
        assert_nothing_recorded(a4_with_image("", &text, PHOTO, FULL_PAGE), 2.5);
        let outside = "q 595 0 0 842 700 0 cm /I Do Q";
        assert_nothing_recorded(a4_with_image("", outside, PHOTO, ""), 2.5);
    }

    #[test]
    fn a_single_tile_needs_no_recording() {
        assert_nothing_recorded(a4_with_image("", FULL_PAGE, PHOTO, ""), 1.2);
        let corner = "q 100 0 0 100 0 742 cm /I Do Q";
        assert_nothing_recorded(a4_with_image("", corner, PHOTO, ""), 2.5);
    }

    #[test]
    fn other_content_outweighs_the_image() {
        let with = |what: &str, times| {
            let content = FULL_PAGE.to_owned() + &format!(" {what}").repeat(times);
            a4_with_image("", &content, PHOTO, "")
        };
        let path = "0 0 m 50 50 l S";
        let (areas, _) = recorded(with(path, 400), 2.5);
        assert!(areas.iter().all(Option::is_some));
        assert_nothing_recorded(with(path, 600), 2.5);
        assert_nothing_recorded(with("/G gs 0 0 50 50 re f", 1), 2.5);

        // The first tile shows only one of these images, its neighbors others.
        let photos: String = (0..8)
            .map(|i| format!("q 297 0 0 210 {} {} cm /I Do Q ", i % 2 * 297, i / 2 * 210))
            .collect();
        let (areas, _) = recorded(a4_with_image("", &photos, PHOTO, ""), 5.0);
        assert_eq!(areas[0], None);
    }

    #[test]
    fn recordings_are_limited_at_large_zooms() {
        let (areas, grid) = recorded(a4_with_image("", FULL_PAGE, PHOTO, ""), 20.0);
        assert_eq!((grid.cols, grid.rows), (12, 17));
        let middle = areas[8 * 12 + 6].unwrap();
        let expected = Area {
            x: 2 * 1024,
            y: 4 * 1024,
            width: 9 * 1024,
            height: 9 * 1024,
        };
        assert_eq!(middle, expected);
    }

    #[test]
    fn huge_images_are_not_kept() {
        let grid = TileGrid::with_edge(
            Size {
                width: 595.0,
                height: 842.0,
            },
            20.0,
            1024,
        );
        let tile = Area::of_tile(&grid, 0, 0).unwrap();
        let page = |pixels| Contents {
            images: vec![PlacedImage {
                rect: Rect::new(0.0, 0.0, 595.0, 842.0),
                pixels,
            }],
            ..Contents::default()
        };
        assert!(page(100e6).area_to_record(&grid, &tile).is_some());
        assert_eq!(page(140e6).area_to_record(&grid, &tile), None);
    }
}
