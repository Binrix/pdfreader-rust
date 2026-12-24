//! Scrolling of the long lists in the sidebar.
//!
//! The lists hold thousands of rows, of which only the visible ones exist in
//! the window. All positions are device pixels from the top of the list.

use std::time::Duration;

use crate::scroll;

/// Scroll position of a list.
#[derive(Debug, Default)]
pub struct ListScroll {
    offset: f64,
    /// Exact position while easing; the offset itself is a whole number.
    position: f64,
    target: Option<f64>,
}

/// How long a list is and how much of it is visible.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Extent {
    pub content: f64,
    pub view: f64,
}

impl Extent {
    fn clamp(self, offset: f64) -> f64 {
        offset
            .clamp(0.0, (self.content - self.view).max(0.0))
            .round()
    }
}

impl ListScroll {
    /// Returns how much of the list is scrolled out above the view.
    pub fn offset(&self) -> f64 {
        self.offset
    }

    /// Returns `true` while the list is on its way to a target.
    pub fn is_active(&self) -> bool {
        self.target.is_some()
    }

    /// Scrolls to an offset, at once or, with `smooth`, by [`advance`](Self::advance).
    pub fn scroll_to(&mut self, offset: f64, extent: Extent, smooth: bool) {
        let goal = extent.clamp(offset);
        if !smooth || goal == self.offset {
            self.offset = goal;
            self.target = None;
            return;
        }
        if self.target.is_none() {
            self.position = self.offset;
        }
        self.target = Some(goal);
    }

    /// Scrolls by a distance, continuing from the target of a movement under way.
    pub fn scroll_by(&mut self, distance: f64, extent: Extent, smooth: bool) {
        let from = self.target.unwrap_or(self.offset);
        self.scroll_to(from + distance, extent, smooth);
    }

    /// Scrolls just far enough to show `top..bottom` with `margin` around it.
    pub fn reveal(&mut self, top: f64, bottom: f64, margin: f64, extent: Extent) {
        let from = self.target.unwrap_or(self.offset);
        // The top wins if the view is too small for all of it.
        let to = from.max(bottom + margin - extent.view).min(top - margin);
        if to != from {
            self.scroll_to(to, extent, false);
        }
    }

    /// Follows rows that have moved down by `distance`, up if negative, so that they stay in place.
    pub fn shift(&mut self, distance: f64) {
        self.offset += distance;
        self.position += distance;
        self.target = self.target.map(|t| t + distance);
    }

    /// Keeps the position valid after the list or the view has changed its size.
    pub fn fit(&mut self, extent: Extent) {
        self.offset = extent.clamp(self.offset);
        self.target = self.target.map(|t| extent.clamp(t));
    }

    /// Moves towards the target by the time `elapsed` since the last call.
    pub fn advance(&mut self, elapsed: Duration) {
        let Some(target) = self.target else { return };
        self.position += (target - self.position) * scroll::eased(elapsed);
        if (target - self.position).abs() < 0.5 {
            self.position = target;
            self.target = None;
        }
        self.offset = self.position.round();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: Extent = Extent {
        content: 1000.0,
        view: 300.0,
    };

    fn at(offset: f64) -> ListScroll {
        let mut s = ListScroll::default();
        s.scroll_to(offset, LIST, false);
        s
    }

    #[test]
    fn stays_within_the_list() {
        assert_eq!(at(-5.0).offset(), 0.0);
        assert_eq!(at(5000.0).offset(), 700.0);
        let mut s = at(700.0);
        s.fit(Extent {
            content: 100.0,
            view: 300.0,
        });
        assert_eq!(s.offset(), 0.0);
    }

    #[test]
    fn revealing_moves_as_little_as_possible() {
        let mut s = at(100.0);
        s.reveal(150.0, 200.0, 20.0, LIST);
        assert_eq!(s.offset(), 100.0, "already visible");
        s.reveal(90.0, 140.0, 20.0, LIST);
        assert_eq!(s.offset(), 70.0);
        s.reveal(400.0, 450.0, 20.0, LIST);
        assert_eq!(s.offset(), 170.0);
        s.reveal(500.0, 900.0, 20.0, LIST);
        assert_eq!(s.offset(), 480.0, "too tall: show its top");
    }

    #[test]
    fn easing_ends_exactly_at_the_target() {
        let mut s = at(0.0);
        s.scroll_by(50.0, LIST, true);
        s.scroll_by(50.0, LIST, true);
        let mut last = 0.0;
        while s.is_active() {
            s.advance(Duration::from_millis(8));
            assert!(s.offset() >= last && s.offset().fract() == 0.0);
            last = s.offset();
        }
        assert_eq!(last, 100.0);
    }

    #[test]
    fn rows_that_come_in_above_do_not_disturb_the_easing() {
        let mut s = at(100.0);
        s.scroll_by(50.0, LIST, true);
        s.advance(Duration::from_millis(8));
        let before = s.offset();
        s.shift(300.0);
        assert_eq!(s.offset(), before + 300.0);
        s.advance(Duration::from_secs(5));
        assert_eq!(s.offset(), 450.0);
    }

    #[test]
    fn a_shorter_list_moves_the_target_too() {
        let mut s = at(0.0);
        s.scroll_by(700.0, LIST, true);
        s.fit(Extent {
            content: 400.0,
            view: 300.0,
        });
        s.advance(Duration::from_secs(5));
        assert_eq!(s.offset(), 100.0);
    }
}
