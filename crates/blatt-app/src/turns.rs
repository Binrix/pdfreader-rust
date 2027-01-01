//! Converts between pages as the opened file has them and as the window shows them.
//!
//! Text, links, matches and the outline are read from the opened file, and nothing the user does
//! to the pages changes that. So nothing has to be read again after an edit. Whatever is shown or
//! pointed at goes through a [`Turn`] instead.

use blatt_doc::{Pages, Rotation};
use blatt_render::Size;
use blatt_text::{Point, Rect};
use blatt_view::{PagePoint, PageSlot};

/// How far the user has turned a page, and its size.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Turn {
    rotation: Rotation,
    /// Size of the page as the window shows it, in points.
    width: f32,
    height: f32,
}

impl Turn {
    /// Describes a page that is `size` points large after it has been turned.
    pub fn new(rotation: Rotation, size: Size) -> Self {
        Self {
            rotation,
            width: size.width,
            height: size.height,
        }
    }

    /// Describes the page `slot`, of which `pages` tells how far it has been turned.
    pub fn of(pages: &Pages, slot: &PageSlot) -> Self {
        let page = pages.get(slot.index as usize);
        Self::new(
            page.map(|page| page.rotation).unwrap_or_default(),
            slot.size,
        )
    }

    /// Returns whether the page is as the opened file has it.
    pub fn is_none(self) -> bool {
        self.rotation == Rotation::R0
    }

    /// Returns where a point of the opened file is shown.
    pub fn shown(self, p: Point) -> Point {
        let (x, y) = match self.rotation {
            Rotation::R0 => (p.x, p.y),
            Rotation::R90 => (self.width - p.y, p.x),
            Rotation::R180 => (self.width - p.x, self.height - p.y),
            Rotation::R270 => (p.y, self.height - p.x),
        };
        Point { x, y }
    }

    /// Returns which point of the opened file is shown at `p`.
    pub fn in_file(self, p: Point) -> Point {
        let (x, y) = match self.rotation {
            Rotation::R0 => (p.x, p.y),
            Rotation::R90 => (p.y, self.width - p.x),
            Rotation::R180 => (self.width - p.x, self.height - p.y),
            Rotation::R270 => (self.height - p.y, p.x),
        };
        Point { x, y }
    }

    /// Does the same as [`in_file`](Self::in_file) for a place in the document.
    pub fn place_in_file(self, place: PagePoint) -> PagePoint {
        if self.is_none() {
            return place;
        }
        let p = self.in_file(Point {
            x: place.x as f32,
            y: place.y as f32,
        });
        PagePoint {
            x: f64::from(p.x),
            y: f64::from(p.y),
            ..place
        }
    }

    /// Returns where an area of the opened file is shown.
    pub fn area_shown(self, r: &Rect) -> Rect {
        self.area(r, Self::shown)
    }

    /// Returns which area of the opened file is shown there.
    pub fn area_in_file(self, r: &Rect) -> Rect {
        self.area(r, Self::in_file)
    }

    fn area(self, r: &Rect, to: impl Fn(Self, Point) -> Point) -> Rect {
        if self.is_none() {
            return *r;
        }
        let (a, b) = (
            to(self, Point { x: r.x0, y: r.y0 }),
            to(self, Point { x: r.x1, y: r.y1 }),
        );
        Rect {
            x0: a.x.min(b.x),
            y0: a.y.min(b.y),
            x1: a.x.max(b.x),
            y1: a.y.max(b.y),
        }
    }
}

/// Returns the size of a page of `size` after it has been turned by `rotation`.
pub fn turned(size: Size, rotation: Rotation) -> Size {
    match rotation {
        Rotation::R0 | Rotation::R180 => size,
        Rotation::R90 | Rotation::R270 => Size {
            width: size.height,
            height: size.width,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Rotation; 4] = [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270];
    const FILE: Size = Size {
        width: 200.0,
        height: 300.0,
    };

    #[test]
    fn corners_go_where_the_page_is_turned_to() {
        // The upper left corner of the page.
        let corner = Point { x: 0.0, y: 0.0 };
        let expected = [(0.0, 0.0), (300.0, 0.0), (200.0, 300.0), (0.0, 200.0)];
        for (rotation, (x, y)) in ALL.into_iter().zip(expected) {
            let turn = Turn::new(rotation, turned(FILE, rotation));
            assert_eq!(turn.shown(corner), Point { x, y }, "{rotation:?}");
        }
    }

    #[test]
    fn both_ways_undo_each_other() {
        for rotation in ALL {
            let turn = Turn::new(rotation, turned(FILE, rotation));
            let p = Point { x: 30.0, y: 70.0 };
            assert_eq!(turn.in_file(turn.shown(p)), p);
            let area = Rect {
                x0: 30.0,
                y0: 70.0,
                x1: 50.0,
                y1: 80.0,
            };
            let shown = turn.area_shown(&area);
            assert!(shown.x0 < shown.x1 && shown.y0 < shown.y1);
            assert!(shown.contains(turn.shown(p)));
            assert_eq!(turn.area_in_file(&shown), area);
            let sides = (shown.width(), shown.height());
            let is_on_its_side = rotation.quarters() % 2 == 1;
            assert_eq!(
                sides,
                if is_on_its_side {
                    (10.0, 20.0)
                } else {
                    (20.0, 10.0)
                }
            );
        }
    }

    #[test]
    fn pages_that_nobody_has_turned_keep_their_exact_positions() {
        let turn = Turn::new(Rotation::R0, FILE);
        let place = PagePoint {
            page: 3,
            x: 0.1,
            y: 1.0 / 3.0,
        };
        assert_eq!(turn.place_in_file(place), place);
        assert!(turn.is_none() && Turn::default().is_none());
    }
}
