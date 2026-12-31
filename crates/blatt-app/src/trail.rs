//! The places that jumps have left behind, to go back to them.

use std::collections::VecDeque;

use crate::spot::Spot;

/// Most places to remember in each direction.
const LIMIT: usize = 100;

/// Where the user has been.
#[derive(Debug, Clone, Default)]
pub struct Trail {
    behind: VecDeque<Spot>,
    ahead: Vec<Spot>,
}

impl Trail {
    /// Notes a jump that leaves `here`. From now on there is nothing to go forward to.
    pub fn leave(&mut self, here: Spot) {
        self.ahead.clear();
        if self.behind.len() == LIMIT {
            self.behind.pop_front();
        }
        self.behind.push_back(here);
    }

    /// Forgets which part of a page was in view for all pages that `has_changed` names. Going
    /// back then leads to their start.
    pub fn forget_corners(&mut self, has_changed: impl Fn(u32) -> bool) {
        for spot in self.behind.iter_mut().chain(&mut self.ahead) {
            spot.corner = spot
                .corner
                .filter(|corner| !has_changed(corner.page) && !has_changed(spot.page));
        }
    }

    /// Returns the place before the last jump. `here` is where to come back to.
    pub fn back(&mut self, here: Spot) -> Option<Spot> {
        let to = self.behind.pop_back()?;
        self.ahead.push(here);
        Some(to)
    }

    /// Returns the place that the last [`back`](Self::back) has left.
    pub fn forward(&mut self, here: Spot) -> Option<Spot> {
        let to = self.ahead.pop()?;
        self.behind.push_back(here);
        Some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(page: u32) -> Spot {
        Spot { page, corner: None }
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
        trail.leave(corner(2));
        trail.leave(corner(5));
        trail.forget_corners(|page| page == 4);
        assert_eq!(trail.back(on(9)), Some(on(5)));
        assert_eq!(trail.back(on(9)), Some(corner(2)));
    }

    #[test]
    fn back_and_forward_undo_each_other() {
        let mut trail = Trail::default();
        assert_eq!(trail.back(on(1)), None);
        assert_eq!(trail.forward(on(1)), None);
        trail.leave(on(1));
        trail.leave(on(5));
        assert_eq!(trail.back(on(9)), Some(on(5)));
        // The user has scrolled on before going back again.
        assert_eq!(trail.back(on(6)), Some(on(1)));
        assert_eq!(trail.back(on(1)), None);
        assert_eq!(trail.forward(on(1)), Some(on(6)));
        assert_eq!(trail.forward(on(6)), Some(on(9)));
        assert_eq!(trail.forward(on(9)), None);
        assert_eq!(trail.back(on(9)), Some(on(6)));
    }

    #[test]
    fn a_new_jump_forgets_what_was_ahead() {
        let mut trail = Trail::default();
        trail.leave(on(1));
        trail.back(on(2));
        trail.leave(on(1));
        assert_eq!(trail.forward(on(3)), None);
        assert_eq!(trail.back(on(3)), Some(on(1)));
        assert_eq!(trail.back(on(1)), None);
    }

    #[test]
    fn only_the_latest_places_are_kept() {
        let mut trail = Trail::default();
        for page in 0..1000 {
            trail.leave(on(page));
        }
        let mut here = on(1000);
        for page in (900..1000).rev() {
            here = trail.back(here).unwrap();
            assert_eq!(here, on(page));
        }
        assert_eq!(trail.back(here), None);
        assert_eq!(trail.forward(here), Some(on(901)));
    }
}
