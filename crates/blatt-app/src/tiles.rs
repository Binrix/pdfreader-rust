//! Keeps the tiles on screen in step with the viewer core's frames.
//!
//! Slint keeps one GPU texture per image element and uploads it again
//! whenever the element is new or its image is set. Changing as few elements
//! as possible is therefore what keeps zooming smooth: positions live in a
//! model of their own, and elements are only moved, not rebuilt.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use blatt_view::{Drawable, Frame, GpuTile, PageSlot, Point, Rect};
use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::Area;

/// The tile elements of the document view, in drawing order.
pub struct TileList {
    /// Tile ids of the elements.
    ids: Vec<u64>,
    /// Document area of each element, relative to the origin.
    areas: Vec<Rect>,
    image_model: Rc<VecModel<Image>>,
    area_model: Rc<VecModel<Area>>,
}

/// A tile and where all of it goes, in document pixels.
struct Placed<'a> {
    tile: &'a GpuTile,
    area: Rect,
}

impl TileList {
    /// Creates an empty list.
    pub fn new() -> Self {
        Self {
            ids: Vec::new(),
            areas: Vec::new(),
            image_model: Rc::default(),
            area_model: Rc::default(),
        }
    }

    /// Returns the model with one image per tile.
    pub fn images(&self) -> ModelRc<Image> {
        self.image_model.clone().into()
    }

    /// Returns the model with the area of each tile, in the same order as the images.
    pub fn areas(&self) -> ModelRc<Area> {
        self.area_model.clone().into()
    }

    /// Shows the tiles of `frame`, placed relative to `origin`.
    ///
    /// Returns the number of images that are new to the GPU.
    pub fn show(&mut self, frame: &Frame, origin: Point) -> usize {
        let rows: HashMap<u64, usize> = self.ids.iter().copied().zip(0..).collect();
        let placed = place(frame, &rows);
        let old: Vec<Option<usize>> = placed
            .iter()
            .map(|p| rows.get(&p.tile.id).copied())
            .collect();
        let stays = longest_increasing(&old);

        let mut kept = vec![false; self.ids.len()];
        for (row, _) in old.iter().zip(&stays).filter(|(_, stays)| **stays) {
            if let Some(row) = *row {
                kept[row] = true;
            }
        }
        for row in (0..kept.len()).rev().filter(|&row| !kept[row]) {
            self.ids.remove(row);
            self.areas.remove(row);
            self.image_model.remove(row);
            self.area_model.remove(row);
        }

        let mut uploads = 0;
        for (row, (p, stays)) in placed.iter().zip(stays).enumerate() {
            let area = Rect::new(
                p.area.x - origin.x,
                p.area.y - origin.y,
                p.area.width,
                p.area.height,
            );
            if stays {
                if self.areas[row] != area {
                    self.areas[row] = area;
                    self.area_model.set_row_data(row, area.into());
                }
            } else {
                self.ids.insert(row, p.tile.id);
                self.areas.insert(row, area);
                // The area first: an element reads it as soon as its image exists.
                self.area_model.insert(row, area.into());
                let image = image(&p.tile.rgba, p.tile.width, p.tile.height);
                self.image_model.insert(row, image);
                uploads += 1;
            }
        }
        uploads
    }

    /// Returns whether no tile is shown.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Removes all tiles.
    pub fn clear(&mut self) {
        self.ids.clear();
        self.areas.clear();
        self.image_model.clear();
        self.area_model.clear();
    }
}

impl From<Rect> for Area {
    fn from(r: Rect) -> Self {
        Self {
            x: r.x as f32,
            y: r.y as f32,
            width: r.width as f32,
            height: r.height as f32,
        }
    }
}

/// Copies rendered pixels for Slint.
pub fn image(rgba: &[u8], width: u32, height: u32) -> Image {
    Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        rgba, width, height,
    ))
}

/// Merges the pieces the core cut out of stand-in tiles and sorts the tiles for drawing.
///
/// The core clips stand-ins to the gaps they fill. Pages are opaque and sharp
/// tiles are drawn last, so whole stand-ins look the same, and their elements
/// stay as they are while the gaps shrink. Within a zoom level tiles do not
/// overlap; there, the order of the existing elements wins.
fn place<'a>(frame: &'a Frame, rows: &HashMap<u64, usize>) -> Vec<Placed<'a>> {
    let mut levels: Vec<(bool, f32)> = Vec::new();
    let mut seen = HashSet::new();
    let mut out: Vec<(usize, usize, Placed)> = Vec::new();
    for d in &frame.tiles {
        let level = (d.sharp, d.tile.scale);
        let rank = levels.iter().position(|&l| l == level).unwrap_or_else(|| {
            levels.push(level);
            levels.len() - 1
        });
        if seen.insert(d.tile.id) {
            let row = rows.get(&d.tile.id).copied().unwrap_or(usize::MAX);
            let page = frame.pages.iter().find(|p| p.index == d.tile.page);
            let area = whole(d, page);
            out.push((
                rank,
                row,
                Placed {
                    tile: &d.tile,
                    area,
                },
            ));
        }
    }
    out.sort_by_key(|&(rank, row, ref p)| (rank, row, p.tile.id));
    out.into_iter().map(|(_, _, p)| p).collect()
}

/// Returns the area of the whole tile that `d` shows a part of, `page` being its page.
fn whole(d: &Drawable, page: Option<&PageSlot>) -> Rect {
    if d.sharp {
        return d.dst;
    }
    let (fx, fy) = (d.dst.width / d.src.width, d.dst.height / d.src.height);
    let x = d.dst.x - d.src.x * fx;
    let y = d.dst.y - d.src.y * fy;
    // Page sizes round up at every zoom level, so an enlarged tile can reach past the page.
    let (page_right, page_bottom) =
        page.map_or((f64::MAX, f64::MAX), |p| (p.rect.right(), p.rect.bottom()));
    let right = (x + f64::from(d.tile.width) * fx).min(page_right);
    let bottom = (y + f64::from(d.tile.height) * fy).min(page_bottom);
    // Whole pixels, rounded outwards: otherwise neighbors leave hairline gaps.
    Rect::new(
        x.floor(),
        y.floor(),
        right.ceil() - x.floor(),
        bottom.ceil() - y.floor(),
    )
}

/// Marks the longest run of present values that is already in ascending order.
///
/// Everything else has to be inserted anew.
fn longest_increasing(values: &[Option<usize>]) -> Vec<bool> {
    // `ends[n]` is where the best run of length n + 1 ends; `previous` links runs together.
    let mut ends: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; values.len()];
    for (i, value) in values.iter().enumerate() {
        if value.is_none() {
            continue;
        }
        let length = ends.partition_point(|&e| values[e] < *value);
        previous[i] = length.checked_sub(1).map(|l| ends[l]);
        match ends.get_mut(length) {
            Some(end) => *end = i,
            None => ends.push(i),
        }
    }
    let mut marked = vec![false; values.len()];
    let mut next = ends.last().copied();
    while let Some(i) = next {
        marked[i] = true;
        next = previous[i];
    }
    marked
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn tile(id: u64, scale: f32) -> Arc<GpuTile> {
        Arc::new(GpuTile {
            id,
            page: 0,
            scale,
            x: 0,
            y: 0,
            width: 4,
            height: 4,
            rgba: vec![255; 64],
        })
    }

    fn drawable(id: u64, scale: f32, sharp: bool, dst: Rect) -> Drawable {
        Drawable {
            tile: tile(id, scale),
            src: Rect::new(0.0, 0.0, 4.0, 4.0),
            dst,
            sharp,
        }
    }

    /// A frame of tiles without their pages.
    fn frame(tiles: &[Drawable]) -> Frame {
        Frame {
            tiles: tiles.to_vec(),
            ..Frame::default()
        }
    }

    fn sharp(id: u64, x: f64) -> Drawable {
        drawable(id, 1.0, true, Rect::new(x, 0.0, 4.0, 4.0))
    }

    /// Checks that both models hold what the list believes.
    fn assert_in_step(list: &TileList) {
        assert_eq!(list.ids.len(), list.image_model.row_count());
        let areas: Vec<Area> = list.area_model.iter().collect();
        let expected: Vec<Area> = list.areas.iter().map(|&r| r.into()).collect();
        assert_eq!(areas, expected);
    }

    #[test]
    fn longest_run_is_found() {
        let marks = |v: &[i64]| {
            let v: Vec<Option<usize>> = v.iter().map(|&n| usize::try_from(n).ok()).collect();
            longest_increasing(&v)
        };
        assert_eq!(marks(&[]), Vec::<bool>::new());
        assert_eq!(marks(&[-1, -1]), [false, false]);
        assert_eq!(marks(&[0, 1, 2]), [true, true, true]);
        assert_eq!(marks(&[5, 0, -1, 1]), [false, true, false, true]);
        assert_eq!(marks(&[3, 4, 5, 0, 1]), [true, true, true, false, false]);
    }

    #[test]
    fn scrolling_uploads_only_new_tiles() {
        let mut list = TileList::new();
        let origin = Point::default();
        assert_eq!(
            list.show(&frame(&[sharp(1, 0.0), sharp(2, 4.0)]), origin),
            2
        );
        assert_eq!(
            list.show(&frame(&[sharp(2, 4.0), sharp(3, 8.0)]), origin),
            1
        );
        assert_eq!(list.ids, [2, 3]);
        assert_in_step(&list);
    }

    #[test]
    fn a_new_origin_moves_without_uploading() {
        let mut list = TileList::new();
        list.show(&frame(&[sharp(1, 100.0)]), Point::default());
        assert_eq!(
            list.show(&frame(&[sharp(1, 100.0)]), Point::new(90.0, 0.0)),
            0
        );
        assert_eq!(list.areas[0].x, 10.0);
        assert_in_step(&list);
    }

    #[test]
    fn zooming_keeps_the_old_tiles_as_they_are() {
        let mut list = TileList::new();
        let origin = Point::default();
        // Arrived in this order, which is not the order of their ids.
        list.show(&frame(&[sharp(5, 0.0)]), origin);
        list.show(&frame(&[sharp(5, 0.0), sharp(2, 4.0)]), origin);
        assert_eq!(list.ids, [5, 2]);

        let old = |id, x| drawable(id, 1.0, false, Rect::new(x, 0.0, 8.0, 8.0));
        assert_eq!(list.show(&frame(&[old(2, 8.0), old(5, 0.0)]), origin), 0);
        assert_eq!(list.areas[0], Rect::new(0.0, 0.0, 8.0, 8.0));

        // The first sharp tile goes on top of the old ones.
        let new = drawable(9, 2.0, true, Rect::new(0.0, 0.0, 4.0, 4.0));
        assert_eq!(
            list.show(&frame(&[old(2, 8.0), old(5, 0.0), new]), origin),
            1
        );
        assert_eq!(list.ids, [5, 2, 9]);
        assert_in_step(&list);
    }

    #[test]
    fn levels_are_drawn_in_the_order_of_the_core() {
        let mut list = TileList::new();
        let area = Rect::new(0.0, 0.0, 4.0, 4.0);
        let coarse = drawable(8, 0.5, false, area);
        let finer = drawable(3, 2.0, false, area);
        let new = drawable(1, 1.0, true, area);
        list.show(
            &frame(&[coarse.clone(), finer.clone(), new.clone()]),
            Point::default(),
        );
        assert_eq!(list.ids, [8, 3, 1]);
        // Once the order changes, tiles are moved, not lost.
        list.show(&frame(&[finer, coarse, new]), Point::default());
        assert_eq!(list.ids, [3, 8, 1]);
        assert_in_step(&list);
    }

    #[test]
    fn pieces_of_a_stand_in_become_one_whole_tile() {
        let t = tile(1, 1.0);
        let piece = |sx: f64, dx: f64| Drawable {
            tile: Arc::clone(&t),
            src: Rect::new(sx, 1.0, 1.0, 1.0),
            dst: Rect::new(dx, 102.0, 2.0, 2.0),
            sharp: false,
        };
        let mut list = TileList::new();
        // Pixels 1 and 3 of a tile at x = 100, magnified twice.
        let shown = [piece(1.0, 102.0), piece(3.0, 106.0)];
        assert_eq!(list.show(&frame(&shown), Point::default()), 1);
        assert_eq!(list.areas, [Rect::new(100.0, 100.0, 8.0, 8.0)]);
    }

    #[test]
    fn stand_ins_leave_no_hairline_gaps() {
        let t = tile(1, 1.0);
        let d = Drawable {
            tile: t,
            src: Rect::new(0.0, 0.0, 4.0, 4.0),
            dst: Rect::new(10.3, 10.0, 5.0, 5.0),
            sharp: false,
        };
        assert_eq!(whole(&d, None), Rect::new(10.0, 10.0, 6.0, 5.0));

        let page = PageSlot {
            index: 0,
            size: blatt_render::Size {
                width: 5.0,
                height: 4.0,
            },
            rect: Rect::new(10.0, 10.0, 5.0, 4.0),
        };
        let inside = Rect::new(10.0, 10.0, 5.0, 4.0);
        assert_eq!(whole(&d, Some(&page)), inside, "not past the page");
    }
}
