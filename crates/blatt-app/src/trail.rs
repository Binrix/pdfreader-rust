//! The places that jumps have left behind, to go back to them.

use std::collections::VecDeque;

use blatt_view::PagePoint;

/// Most places to remember in each direction.
const LIMIT: usize = 100;

/// Where the user has been. Each place is what was in the top left corner of the view.
#[derive(Debug, Clone, Default)]
pub struct Trail {
    behind: VecDeque<PagePoint>,
    ahead: Vec<PagePoint>,
}

impl Trail {
    /// Notes a jump that leaves `here`. From now on there is nothing to go forward to.
    pub fn leave(&mut self, here: PagePoint) {
        self.ahead.clear();
        if self.behind.len() == LIMIT {
            self.behind.pop_front();
        }
        self.behind.push_back(here);
    }

    /// Returns the place before the last jump. `here` is where to come back to.
    pub fn back(&mut self, here: PagePoint) -> Option<PagePoint> {
        let to = self.behind.pop_back()?;
        self.ahead.push(here);
        Some(to)
    }

    /// Returns the place that the last [`back`](Self::back) has left.
    pub fn forward(&mut self, here: PagePoint) -> Option<PagePoint> {
        let to = self.ahead.pop()?;
        self.behind.push_back(here);
        Some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(page: u32) -> PagePoint {
        PagePoint {
            page,
            x: 0.0,
            y: 7.0,
        }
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
