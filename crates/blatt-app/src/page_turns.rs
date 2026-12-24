//! When the mouse turns a page: with the wheel, and while it drags past the edge of the view.
//!
//! Only used while one row of pages is in view at a time. A wheel can turn faster than anybody
//! can look, and a touchpad goes on by itself for a second after the fingers have left it, so
//! not every movement at the end of a page may turn it.

use std::time::{Duration, Instant};

/// Movement that turns a page, in logical pixels; Slint reports 60 per notch of a wheel.
const NOTCH: f32 = 60.0;
/// Movements from this size on come from a wheel with notches, see `motion::NOTCH`.
const SMALLEST_NOTCH: f32 = 30.0;
/// Shortest time between two turns of the page, and between the last movement on a page and
/// the turn to the next one. Whoever wants to be faster holds a key or pulls the scroll bar.
const PAUSE: Duration = Duration::from_millis(150);
/// How long a touchpad has to be silent until its next movement is a new gesture.
const SILENCE: Duration = Duration::from_millis(100);
/// How long the mouse has to be past the edge of the view at the end of a page.
const PATIENCE: Duration = Duration::from_millis(600);

/// What a movement of the wheel does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    /// Scroll on the page.
    Scroll,
    /// Turn to the next page in the direction of the movement.
    Turn,
    Nothing,
}

/// Decides which movements turn the page.
#[derive(Debug, Default)]
pub struct PageTurns {
    /// The last movement of the wheel.
    last: Option<Instant>,
    /// When the wheel last scrolled or turned a page.
    done: Option<Instant>,
    /// Movement at the end of a page that has not turned it yet, positive for upwards.
    sum: f32,
    /// Whether the current gesture on a touchpad has already done something.
    is_spent: bool,
    /// How long the mouse has dragged past the edge.
    dragged: Duration,
}

impl PageTurns {
    /// Takes in a movement of the wheel in logical pixels.
    ///
    /// `is_at_end` tells whether the page ends in that direction.
    pub fn wheel(&mut self, delta: f32, is_at_end: bool, now: Instant) -> Wheel {
        if !delta.is_finite() {
            return Wheel::Nothing;
        }
        let since = |time: Option<Instant>| time.map(|time| now.duration_since(time));
        let is_new = since(self.last).is_none_or(|time| time >= SILENCE);
        self.last = Some(now);
        if is_new || self.sum * delta < 0.0 {
            self.sum = 0.0;
        }
        if !is_at_end {
            self.sum = 0.0;
            self.is_spent = true;
            self.done = Some(now);
            return Wheel::Scroll;
        }
        let is_notch = delta.abs() >= SMALLEST_NOTCH;
        self.is_spent &= !is_new && !is_notch;
        if self.is_spent || since(self.done).is_some_and(|time| time < PAUSE) {
            return Wheel::Nothing;
        }
        self.sum += delta;
        if !is_notch && self.sum.abs() < NOTCH {
            return Wheel::Nothing;
        }
        self.sum = 0.0;
        self.is_spent = true;
        self.done = Some(now);
        Wheel::Turn
    }

    /// Returns whether to turn the page because the mouse has dragged past its end.
    ///
    /// `elapsed` is the time since the last call, or `None` if the mouse is not there.
    pub fn drag(&mut self, elapsed: Option<Duration>) -> bool {
        let Some(elapsed) = elapsed else {
            self.dragged = Duration::ZERO;
            return false;
        };
        self.dragged += elapsed;
        let turns = self.dragged >= PATIENCE;
        if turns {
            self.dragged = Duration::ZERO;
        }
        turns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOWN: f32 = -60.0;

    /// A wheel at the end of every page it turns to, with a clock of its own.
    struct Mouse {
        turns: PageTurns,
        now: Instant,
    }

    impl Mouse {
        fn new() -> Self {
            Self {
                turns: PageTurns::default(),
                now: Instant::now(),
            }
        }

        /// Moves the wheel after a pause of some milliseconds.
        fn after(&mut self, pause: u64, delta: f32) -> Wheel {
            self.at(pause, delta, true)
        }

        fn at(&mut self, pause: u64, delta: f32, is_at_end: bool) -> Wheel {
            self.now += Duration::from_millis(pause);
            self.turns.wheel(delta, is_at_end, self.now)
        }

        fn turns(&mut self, count: usize, pause: u64, delta: f32) -> usize {
            let is_turn = |_: &usize| self.after(pause, delta) == Wheel::Turn;
            (0..count).filter(is_turn).count()
        }
    }

    #[test]
    fn each_notch_turns_one_page() {
        let mut mouse = Mouse::new();
        assert_eq!(mouse.turns(5, 160, DOWN), 5);
        assert_eq!(mouse.after(160, -DOWN), Wheel::Turn);
    }

    #[test]
    fn a_wheel_that_spins_stays_readable() {
        let mut mouse = Mouse::new();
        // One second at 100 notches per second, some of them reported together.
        assert!((5..=7).contains(&mouse.turns(100, 10, DOWN)));
        assert_eq!(mouse.after(200, 5.0 * DOWN), Wheel::Turn);
        assert_eq!(mouse.after(1, 5.0 * DOWN), Wheel::Nothing);
    }

    #[test]
    fn the_end_of_a_page_stops_the_wheel_for_a_moment() {
        let mut mouse = Mouse::new();
        assert_eq!(mouse.at(0, DOWN, false), Wheel::Scroll);
        assert_eq!(mouse.after(50, DOWN), Wheel::Nothing);
        assert_eq!(mouse.after(50, DOWN), Wheel::Nothing);
        assert_eq!(mouse.after(50, DOWN), Wheel::Turn);
    }

    #[test]
    fn one_gesture_on_a_touchpad_turns_one_page() {
        let mut mouse = Mouse::new();
        for _ in 0..3 {
            // A swipe that runs out over more than a second.
            assert_eq!(mouse.after(300, -3.0), Wheel::Nothing);
            let turns: usize = (1..120)
                .map(|i| mouse.turns(1, 10, -20.0 * 0.97_f32.powi(i)))
                .sum();
            assert_eq!(turns, 1);
        }
    }

    #[test]
    fn a_gesture_that_scrolls_does_not_turn() {
        let mut mouse = Mouse::new();
        for _ in 0..20 {
            assert_eq!(mouse.at(10, -20.0, false), Wheel::Scroll);
        }
        assert_eq!(mouse.turns(100, 10, -20.0), 0);
        mouse.after(150, -20.0);
        assert_eq!(mouse.turns(10, 10, -20.0), 1);
    }

    #[test]
    fn touching_the_pad_does_not_turn() {
        let mut mouse = Mouse::new();
        assert_eq!(mouse.turns(5, 10, -8.0), 0);
        assert_eq!(mouse.turns(5, 10, 8.0), 0);
        assert_eq!(mouse.after(10, f32::NAN), Wheel::Nothing);
    }

    #[test]
    fn dragging_past_the_end_turns_again_and_again() {
        let mut turns = PageTurns::default();
        let frame = Some(Duration::from_millis(8));
        let count =
            |turns: &mut PageTurns, frames| (0..frames).filter(|_| turns.drag(frame)).count();
        assert_eq!(count(&mut turns, 70), 0);
        assert_eq!(count(&mut turns, 160), 3);
        assert!(!turns.drag(None));
        assert_eq!(count(&mut turns, 70), 0);
    }
}
