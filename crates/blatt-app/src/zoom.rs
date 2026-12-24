//! Zoom steps, fit modes and zooming with the wheel.
//!
//! The viewer core counts zoom in logical pixels per PDF point. The user sees
//! percent of the real size instead: at 100 % one inch on the page takes the
//! 96 logical pixels every desktop assigns to an inch.

use blatt_render::{Size, TileGrid};
use blatt_view::{Arrangement, MAX_ZOOM, MIN_ZOOM};

/// Zoom of the viewer core at which a page appears in its real size.
pub const ACTUAL_SIZE: f32 = 96.0 / 72.0;

/// Zoom steps in percent.
///
/// Steps are fixed so that returning to one finds its tiles in the cache,
/// which is keyed by the exact scale.
const STEPS: [u16; 21] = [
    10, 25, 33, 50, 67, 75, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500, 600, 800, 1200,
    1600,
];

/// How the zoom is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomMode {
    /// A fixed zoom in percent, always one of the steps.
    Percent(u16),
    /// The current page, or the pair it belongs to, fills the width of the view.
    FitWidth,
    /// The current page, or the pair it belongs to, fits into the view as a whole.
    FitPage,
}

impl Default for ZoomMode {
    fn default() -> Self {
        Self::Percent(100)
    }
}

impl ZoomMode {
    /// Returns the step closest to `percent`.
    pub fn nearest(percent: f32) -> Self {
        let distance = |step: u16| (f32::from(step) - percent).abs();
        let step = STEPS
            .into_iter()
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
            .unwrap_or(100);
        Self::Percent(step)
    }

    /// Returns the zoom for the viewer core.
    ///
    /// `row` holds the pages the fit modes refer to.
    pub fn zoom(self, row: RowSize, view: View) -> f32 {
        match self {
            Self::Percent(p) => step_zoom(p),
            Self::FitWidth => row.fit_width(view),
            Self::FitPage => {
                let height = view.height - 2.0 * view.gap;
                row.fit_width(view).min(fit(row.height, height, view))
            }
        }
    }
}

/// The size of a row of pages in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowSize {
    left: Size,
    /// In a pair, the other page; an empty place is as large as its neighbor.
    right: Option<Size>,
    height: f32,
}

impl RowSize {
    /// Returns the size of the row that `page` is in, or `None` if there is no such page.
    pub fn of(arrangement: Arrangement, sizes: &[Size], page: u32) -> Option<Self> {
        sizes.get(page as usize)?;
        let row = arrangement.row(page, sizes.len());
        let (left, right) = match sizes.get(row.start as usize..row.end as usize)? {
            [left, right] => (*left, Some(*right)),
            [page] if arrangement.pairs && sizes.len() > 1 => (*page, Some(*page)),
            [page] => (*page, None),
            _ => return None,
        };
        Some(Self {
            left,
            right,
            height: right.map_or(left.height, |right| right.height.max(left.height)),
        })
    }

    fn fit_width(self, view: View) -> f32 {
        let available = view.width - 2.0 * view.gap;
        let Some(right) = self.right else {
            return fit(self.left.width, available, view);
        };
        let available = available - view.spine;
        let points = self.left.width + right.width;
        let zoom = fit(points, available, view);
        // Each page is rounded up to whole pixels, together at most one too many.
        let width = |page| f64::from(TileGrid::new(page, zoom * view.scale).width_px);
        if width(self.left) + width(right) > available {
            fit(points, available - 1.0, view)
        } else {
            zoom
        }
    }
}

/// The area pages are shown in, in device pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub width: f64,
    pub height: f64,
    /// Device pixels per logical pixel.
    pub scale: f32,
    /// Space around pages in device pixels, as in the viewer's layout.
    pub gap: f64,
    /// Space between the pages of a pair in device pixels, as in the viewer's layout.
    pub spine: f64,
}

/// Returns the core zoom at which `points` fill `pixels`.
fn fit(points: f32, pixels: f64, view: View) -> f32 {
    let zoom = pixels / f64::from(points.max(1.0)) / f64::from(view.scale);
    (zoom as f32).clamp(MIN_ZOOM, MAX_ZOOM)
}

fn step_zoom(percent: u16) -> f32 {
    f32::from(percent) / 100.0 * ACTUAL_SIZE
}

/// Returns a core zoom in whole percent of the real size.
pub fn percent(zoom: f32) -> u32 {
    (zoom / ACTUAL_SIZE * 100.0).round() as u32
}

/// Returns the step that is `count` steps above (or below, if negative) `zoom`.
///
/// Between two steps, as after fitting a page, the next one in the given
/// direction counts as the first step.
pub fn step(zoom: f32, count: i32) -> ZoomMode {
    // Tolerates rounding, so that a step never counts as lying above itself.
    const EPSILON: f32 = 1.001;
    let below = STEPS.partition_point(|&s| step_zoom(s) * EPSILON < zoom);
    let up_to = STEPS.partition_point(|&s| step_zoom(s) <= zoom * EPSILON);
    let index = match count {
        1.. => up_to as i32 + count - 1,
        _ => below as i32 + count,
    };
    ZoomMode::Percent(STEPS[index.clamp(0, STEPS.len() as i32 - 1) as usize])
}

/// Turns wheel movement with Ctrl held into zoom steps.
///
/// Touchpads report a pinch as many small wheel movements; they add up until
/// they amount to a step, so a gesture does not render every value in between.
#[derive(Debug, Default)]
pub struct WheelZoom {
    rest: f32,
}

impl WheelZoom {
    /// Wheel movement per step in logical pixels; Slint reports 60 per notch.
    const STEP: f32 = 60.0;

    /// Adds a wheel movement and returns the steps to zoom in (or out, if negative).
    pub fn add(&mut self, delta: f32) -> i32 {
        if !delta.is_finite() {
            return 0;
        }
        if self.rest * delta < 0.0 {
            self.rest = 0.0;
        }
        self.rest += delta;
        let steps = (self.rest / Self::STEP).trunc();
        self.rest -= steps * Self::STEP;
        steps as i32
    }
}

#[cfg(test)]
mod tests {
    use blatt_view::{Layout, Spacing};

    use super::*;

    const A4: Size = Size {
        width: 595.0,
        height: 842.0,
    };

    fn view(width: f64, height: f64, scale: f32) -> View {
        View {
            width,
            height,
            scale,
            gap: f64::from(16.0 * scale).round(),
            spine: f64::from(4.0 * scale).round(),
        }
    }

    fn one(page: Size) -> RowSize {
        RowSize::of(Arrangement::default(), &[page], 0).unwrap()
    }

    fn step_from(percent: u16, count: i32) -> ZoomMode {
        step(step_zoom(percent), count)
    }

    #[test]
    fn steps_go_up_and_down() {
        assert_eq!(step_from(100, 1), ZoomMode::Percent(110));
        assert_eq!(step_from(100, -1), ZoomMode::Percent(90));
        assert_eq!(step_from(100, 3), ZoomMode::Percent(150));
        assert_eq!(step_from(100, -2), ZoomMode::Percent(75));
    }

    #[test]
    fn every_step_reaches_its_neighbors() {
        for pair in STEPS.windows(2) {
            assert_eq!(step_from(pair[0], 1), ZoomMode::Percent(pair[1]));
            assert_eq!(step_from(pair[1], -1), ZoomMode::Percent(pair[0]));
        }
    }

    #[test]
    fn steps_stop_at_the_ends() {
        assert_eq!(step_from(1600, 1), ZoomMode::Percent(1600));
        assert_eq!(step_from(10, -5), ZoomMode::Percent(10));
    }

    #[test]
    fn all_steps_are_within_the_limits_of_the_core() {
        for s in STEPS {
            assert!((MIN_ZOOM..=MAX_ZOOM).contains(&step_zoom(s)), "{s} %");
        }
    }

    #[test]
    fn stepping_from_a_fitted_zoom_takes_the_next_step() {
        let zoom = 1.37 * ACTUAL_SIZE;
        assert_eq!(step(zoom, 1), ZoomMode::Percent(150));
        assert_eq!(step(zoom, -1), ZoomMode::Percent(125));
    }

    #[test]
    fn percent_is_relative_to_the_real_size() {
        assert_eq!(percent(ACTUAL_SIZE), 100);
        assert_eq!(percent(step_zoom(67)), 67);
        // A4 is 210 mm wide, which is 794 logical pixels at 96 per inch.
        let width = A4.width * ZoomMode::Percent(100).zoom(one(A4), view(1.0, 1.0, 1.0));
        assert_eq!(width.ceil(), 794.0);
    }

    #[test]
    fn nearest_accepts_any_number() {
        assert_eq!(ZoomMode::nearest(104.0), ZoomMode::Percent(100));
        assert_eq!(ZoomMode::nearest(-3.0), ZoomMode::Percent(10));
        assert_eq!(ZoomMode::nearest(1e9), ZoomMode::Percent(1600));
    }

    #[test]
    fn fitted_width_fills_the_view_exactly() {
        for width in (300..3000).map(f64::from) {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let v = view(width, 900.0, scale);
                let zoom = ZoomMode::FitWidth.zoom(one(A4), v);
                let layout = Layout::new(&[A4], zoom * scale, v.gap);
                assert_eq!(layout.width(), width, "{width} px at {scale}");
            }
        }
    }

    #[test]
    fn fitted_page_is_limited_by_the_tighter_side() {
        for v in [view(1250.0, 900.0, 1.25), view(500.0, 2000.0, 1.0)] {
            let zoom = ZoomMode::FitPage.zoom(one(A4), v);
            let layout = Layout::new(&[A4], zoom * v.scale, v.gap);
            assert!(layout.width() <= v.width && layout.height() <= v.height);
            assert!(layout.width() == v.width || layout.height() == v.height);
        }
    }

    #[test]
    fn a_fitted_pair_never_needs_a_scroll_bar() {
        let wide = Size {
            width: 841.89,
            height: 595.276,
        };
        let pairs = Arrangement {
            pairs: true,
            ..Arrangement::default()
        };
        for sizes in [[A4, A4], [A4, wide], [wide, wide]] {
            let row = RowSize::of(pairs, &sizes, 1).unwrap();
            for width in (300..3000).map(f64::from) {
                for scale in [1.0, 1.25, 1.5] {
                    let v = view(width, 700.0, scale);
                    let spacing = Spacing {
                        gap: v.gap,
                        spine: v.spine,
                        view_height: 0.0,
                    };
                    let layout = |zoom: f32| Layout::arranged(&sizes, zoom * scale, pairs, spacing);
                    let filled = layout(ZoomMode::FitWidth.zoom(row, v)).width();
                    assert!((width - 2.0..=width).contains(&filled), "{width}: {filled}");
                    let whole = layout(ZoomMode::FitPage.zoom(row, v));
                    assert!(whole.width() <= width && whole.height() <= 700.0);
                }
            }
        }
    }

    #[test]
    fn a_page_without_a_partner_is_as_large_as_in_a_pair() {
        let book = Arrangement {
            pairs: true,
            cover: true,
            paged: false,
        };
        let sizes = [A4; 4];
        let v = view(1000.0, 700.0, 1.25);
        let zoom = |page| ZoomMode::FitWidth.zoom(RowSize::of(book, &sizes, page).unwrap(), v);
        assert_eq!((zoom(0), zoom(3)), (zoom(1), zoom(1)));
        assert_eq!(RowSize::of(book, &sizes, 4), None);
        assert_eq!(RowSize::of(book, &sizes[..1], 0), Some(one(A4)));
    }

    #[test]
    fn fitting_into_no_space_stays_valid() {
        let zoom = ZoomMode::FitPage.zoom(one(A4), view(0.0, 0.0, 1.0));
        assert_eq!(zoom, MIN_ZOOM);
    }

    #[test]
    fn wheel_notches_are_steps() {
        let mut w = WheelZoom::default();
        assert_eq!(w.add(60.0), 1);
        assert_eq!(w.add(-120.0), -2);
    }

    #[test]
    fn small_movements_add_up() {
        let mut w = WheelZoom::default();
        let steps: i32 = (0..30).map(|_| w.add(4.0)).sum();
        assert_eq!(steps, 2);
    }

    #[test]
    fn turning_back_starts_over() {
        let mut w = WheelZoom::default();
        assert_eq!(w.add(50.0), 0);
        assert_eq!(w.add(-50.0), 0);
        assert_eq!(w.add(-10.0), -1);
        assert_eq!(w.add(f32::NAN), 0);
    }
}
