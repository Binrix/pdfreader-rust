//! The places that jumps have left behind, to go back to them.

use std::collections::VecDeque;

use crate::page_map::{Moves, PageMap};
use crate::spot::Spot;

/// Most places to remember in each direction.
const LIMIT: usize = 100;

/// A place that somebody has left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    /// `None` while its page is deleted.
    spot: Option<Spot>,
    /// Which page of the opened file that is, to find it again once it comes back.
    source: u32,
}

impl Stop {
    /// Describes a place in a window with the pages of `map`.
    pub fn new(spot: Spot, map: &PageMap) -> Option<Self> {
        Some(Self {
            spot: Some(spot),
            source: map.in_file(spot.page)?,
        })
    }
}

/// Where the user has been.
#[derive(Debug, Clone, Default)]
pub struct Trail {
    behind: VecDeque<Stop>,
    ahead: Vec<Stop>,
}

impl Trail {
    /// Notes a jump that leaves `here`. From now on there is nothing to go forward to.
    pub fn leave(&mut self, here: Stop) {
        self.ahead.clear();
        if self.behind.len() == LIMIT {
            self.behind.pop_front();
        }
        self.behind.push_back(here);
    }

    fn stops(&mut self) -> impl Iterator<Item = &mut Stop> {
        self.behind.iter_mut().chain(&mut self.ahead)
    }

    /// Forgets which part of a page was in view for all pages that `has_changed` names. Going
    /// back then leads to their start.
    pub fn forget_corners(&mut self, has_changed: impl Fn(u32) -> bool) {
        for spot in self.stops().filter_map(|stop| stop.spot.as_mut()) {
            spot.corner = spot
                .corner
                .filter(|corner| !has_changed(corner.page) && !has_changed(spot.page));
        }
    }

    /// Goes along with the pages to where an edit has moved them; `map` tells where they are now.
    pub fn rearrange(&mut self, moves: &Moves, map: &PageMap) {
        for stop in self.stops() {
            stop.spot = match stop.spot {
                Some(spot) => spot.rearranged(|page| moves.to(page)),
                None => map
                    .shown(stop.source)
                    .map(|page| Spot { page, corner: None }),
            };
        }
    }

    /// Returns the place before the last jump. `here` is where to come back to.
    ///
    /// Places on deleted pages are passed over.
    pub fn back(&mut self, here: Stop) -> Option<Spot> {
        let found = self.behind.iter().rposition(|stop| stop.spot.is_some())?;
        self.ahead.push(here);
        self.ahead.extend(self.behind.drain(found + 1..).rev());
        self.behind.pop_back()?.spot
    }

    /// Returns the place that the last [`back`](Self::back) has left.
    pub fn forward(&mut self, here: Stop) -> Option<Spot> {
        let found = self.ahead.iter().rposition(|stop| stop.spot.is_some())?;
        self.behind.push_back(here);
        self.behind.extend(self.ahead.drain(found + 1..).rev());
        self.ahead.pop()?.spot
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page_map::tests::{after, back, delete, move_to, unchanged};

    fn on(page: u32) -> Spot {
        Spot { page, corner: None }
    }

    /// A place in a document that nobody has changed.
    fn at(spot: Spot) -> Stop {
        Stop::new(spot, &unchanged(2000)).unwrap()
    }

    #[test]
    fn changed_pages_are_found_again_at_their_start() {
        let corner = |page| Spot {
            page,
            corner: Some(blatt_view::PagePoint {
                page: page - 1,
                x: 0.0,
                y: 9.0,
            }),
        };
        let mut trail = Trail::default();
        trail.leave(at(corner(2)));
        trail.leave(at(corner(5)));
        trail.forget_corners(|page| page == 4);
        assert_eq!(trail.back(at(on(9))), Some(on(5)));
        assert_eq!(trail.back(at(on(9))), Some(corner(2)));
    }

    #[test]
    fn back_and_forward_undo_each_other() {
        let mut trail = Trail::default();
        assert_eq!(trail.back(at(on(1))), None);
        assert_eq!(trail.forward(at(on(1))), None);
        trail.leave(at(on(1)));
        trail.leave(at(on(5)));
        assert_eq!(trail.back(at(on(9))), Some(on(5)));
        // The user has scrolled on before going back again.
        assert_eq!(trail.back(at(on(6))), Some(on(1)));
        assert_eq!(trail.back(at(on(1))), None);
        assert_eq!(trail.forward(at(on(1))), Some(on(6)));
        assert_eq!(trail.forward(at(on(6))), Some(on(9)));
        assert_eq!(trail.forward(at(on(9))), None);
        assert_eq!(trail.back(at(on(9))), Some(on(6)));
    }

    #[test]
    fn places_go_along_with_their_pages() {
        let mut trail = Trail::default();
        for page in [1, 5, 8] {
            trail.leave(at(on(page)));
        }
        let (map, moves) = after(9, vec![move_to(&[8], 0)]);
        trail.rearrange(&moves, &map);
        assert_eq!(trail.back(at(on(4))), Some(on(0)));
        assert_eq!(trail.back(at(on(0))), Some(on(6)));
        assert_eq!(trail.back(at(on(6))), Some(on(2)));
        assert_eq!(trail.forward(at(on(2))), Some(on(6)));
    }

    #[test]
    fn deleted_pages_are_passed_over_until_they_come_back() {
        let mut trail = Trail::default();
        for page in [1, 5, 6, 3] {
            trail.leave(at(on(page)));
        }
        let (map, moves) = after(9, vec![delete(&[5, 6, 3])]);
        trail.rearrange(&moves, &map);
        let here = Stop::new(on(4), &map).unwrap();
        assert_eq!(trail.back(here), Some(on(1)));
        assert_eq!(trail.back(Stop::new(on(1), &map).unwrap()), None);
        // Nothing has been lost on the way.
        trail.rearrange(&back(&moves), &unchanged(9));
        assert_eq!(trail.forward(at(on(1))), Some(on(5)));
        assert_eq!(trail.forward(at(on(5))), Some(on(6)));
        assert_eq!(trail.forward(at(on(6))), Some(on(3)));
        assert_eq!(trail.forward(at(on(3))), Some(on(7)));

        // All of them are gone.
        let mut trail = Trail::default();
        trail.leave(at(on(5)));
        trail.rearrange(&moves, &map);
        assert_eq!(trail.back(here), None);
        assert_eq!(trail.forward(here), None);
    }

    #[test]
    fn a_new_jump_forgets_what_was_ahead() {
        let mut trail = Trail::default();
        trail.leave(at(on(1)));
        trail.back(at(on(2)));
        trail.leave(at(on(1)));
        assert_eq!(trail.forward(at(on(3))), None);
        assert_eq!(trail.back(at(on(3))), Some(on(1)));
        assert_eq!(trail.back(at(on(1))), None);
    }

    #[test]
    fn only_the_latest_places_are_kept() {
        let mut trail = Trail::default();
        for page in 0..1000 {
            trail.leave(at(on(page)));
        }
        let mut here = on(1000);
        for page in (900..1000).rev() {
            here = trail.back(at(here)).unwrap();
            assert_eq!(here, on(page));
        }
        assert_eq!(trail.back(at(here)), None);
        assert_eq!(trail.forward(at(here)), Some(on(901)));
    }
}
