//! Scrolling on while the mouse drags past the edge of the view.

use std::time::Duration;

/// Width of the strip inside the view that counts as past its edge, in logical
/// pixels. In a maximized window the mouse cannot get any further out.
const STRIP: f32 = 12.0;
/// Speed per logical pixel past the edge, in logical pixels per second.
const GAIN: f32 = 18.0;
/// Highest speed in logical pixels per second, about three pages of text.
const FASTEST: f32 = 4000.0;

/// Scrolls faster the further the mouse is out.
#[derive(Debug, Clone, Copy)]
pub struct EdgeScroll {
    /// Where the button was pressed, in logical pixels of the view.
    press: (f32, f32),
    /// Movement of less than a device pixel that is still to be made.
    rest: (f64, f64),
}

impl EdgeScroll {
    /// Begins with a press of the button at `press`, in logical pixels of the view.
    pub fn new(press: (f32, f32)) -> Self {
        Self {
            press,
            rest: (0.0, 0.0),
        }
    }

    /// Returns the speed across and down for a mouse at `at` in a view of this `size`.
    ///
    /// All of these are in logical pixels.
    pub fn speed(&self, at: (f32, f32), size: (f32, f32)) -> (f32, f32) {
        (
            speed(at.0, size.0, self.press.0),
            speed(at.1, size.1, self.press.1),
        )
    }

    /// Returns how many whole device pixels to scroll after the time `elapsed`.
    pub fn advance(&mut self, speed: (f32, f32), scale: f32, elapsed: Duration) -> (f64, f64) {
        let take = |rest: &mut f64, speed: f32| {
            *rest += f64::from(speed * scale) * elapsed.as_secs_f64();
            let whole = rest.trunc();
            *rest -= whole;
            whole
        };
        (
            take(&mut self.rest.0, speed.0),
            take(&mut self.rest.1, speed.1),
        )
    }
}

fn speed(at: f32, size: f32, press: f32) -> f32 {
    // Selecting a word right at the edge must not scroll it away.
    let before = STRIP.min(press).max(0.0);
    let after = STRIP.min(size - press).max(0.0);
    let past = (at - before).min(0.0) + (at - (size - after)).max(0.0);
    (past * GAIN).clamp(-FASTEST, FASTEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (800.0, 600.0);

    #[test]
    fn it_gets_faster_further_out() {
        let edge = EdgeScroll::new((400.0, 300.0));
        let down = |y| edge.speed((400.0, y), SIZE).1;
        assert_eq!(down(300.0), 0.0);
        assert_eq!(down(588.0), 0.0);
        assert!(down(595.0) > 0.0, "within reach of a maximized window");
        assert!(down(650.0) > 2.0 * down(610.0));
        assert_eq!(down(9000.0), FASTEST);
        assert!(down(-10.0) < 0.0 && down(-100.0) < down(-10.0));
        let across = edge.speed((-30.0, 300.0), SIZE);
        assert!(across.0 < 0.0 && across.1 == 0.0);
    }

    #[test]
    fn a_press_near_the_edge_does_not_scroll() {
        let edge = EdgeScroll::new((796.0, 3.0));
        assert_eq!(edge.speed((796.0, 3.0), SIZE), (0.0, 0.0));
        assert_eq!(edge.speed((790.0, 8.0), SIZE), (0.0, 0.0));
        let (across, down) = edge.speed((801.0, -1.0), SIZE);
        assert!(across > 0.0 && down < 0.0);
    }

    #[test]
    fn slow_movements_add_up_to_whole_pixels() {
        let mut edge = EdgeScroll::new((400.0, 300.0));
        let mut sum = 0.0;
        for _ in 0..120 {
            let (_, down) = edge.advance((0.0, 40.0), 1.25, Duration::from_micros(8333));
            assert_eq!(down.fract(), 0.0);
            sum += down;
        }
        assert!((49.0..=50.0).contains(&sum), "{sum}");
        let (across, _) = edge.advance((-1000.0, 0.0), 1.0, Duration::from_millis(10));
        assert_eq!(across, -10.0);
    }
}
