//! Scripted measurements, compiled only with the `bench` feature.
//!
//! ```text
//! blatt --startup file.pdf   quit as soon as the first page is sharp
//! blatt --bench file.pdf     scroll and zoom as in docs/spike-gui-3.md
//! ```
//!
//! With the feature `pixel-check`, `--check-pixels` runs a script of its own
//! and compares every frame, see [`check`](crate::check).
//!
//! Every refresh is drawn while measuring, so dropped frames show up even
//! when nothing moves.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use blatt_view::{Frame, Rect};
use slint::{Timer, TimerMode};

use crate::app::{App, with_app};
use crate::zoom::ZoomMode;

static START: OnceLock<Instant> = OnceLock::new();

/// Steps closest to the scales 1.5, 1.875, 2.344 and 2.93 of the spike, where
/// 100 % meant one pixel per point.
const ZOOMS: [u16; 4] = [113, 141, 176, 220];
/// Device pixels per second, as in the spike.
const SPEED: f64 = 3000.0;
const REFRESH: f64 = 1000.0 / 120.0;

fn since_start() -> f64 {
    START
        .get()
        .map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0)
}

/// One entry of the script.
#[derive(Debug, Clone, Copy)]
enum Act {
    /// Waits for the first sharp page and reports the start.
    FirstSharp,
    /// Forgets the zooms so far and starts a new phase.
    Phase(&'static str),
    Zoom(&'static str, u16),
    Wait(f64),
    Scroll {
        speed: f64,
        seconds: f64,
    },
    /// Turns the mouse wheel by one notch of `distance` pixels every `every` seconds.
    #[cfg(feature = "pixel-check")]
    Wheel {
        distance: f64,
        every: f64,
        seconds: f64,
    },
}

/// What the application has to do next.
enum Order {
    Nothing,
    Zoom(u16),
    ScrollTo(f64),
    #[cfg(feature = "pixel-check")]
    Wheel(f64),
    Quit,
}

struct Phase {
    name: &'static str,
    /// Interval in milliseconds and uploads of each frame.
    frames: Vec<(f64, usize)>,
    incomplete: usize,
}

struct ZoomEvent {
    name: String,
    start: Instant,
    center: Option<f64>,
    sharp: Option<f64>,
    white_frames: usize,
}

/// What the next frame is going to show.
#[derive(Default)]
struct Shown {
    complete: bool,
    center: bool,
    white: bool,
    uploads: usize,
}

/// State of a measurement.
pub struct Bench {
    script: VecDeque<Act>,
    /// When the current entry began, and the scroll position at that time.
    current: Option<(Instant, f64)>,
    phases: Vec<Phase>,
    zooms: Vec<ZoomEvent>,
    shown: Shown,
    last_frame: Option<Instant>,
    first_frame: Option<f64>,
    first_sharp: Option<f64>,
    visible: Option<f64>,
    /// Notches turned by the current entry.
    #[cfg(feature = "pixel-check")]
    notches: u32,
}

fn full_script() -> VecDeque<Act> {
    let scroll = |speed, seconds| Act::Scroll { speed, seconds };
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(0.7),
        Act::Phase("scroll at 1.5"),
        scroll(SPEED, 5.0),
        Act::Phase("zoom steps"),
    ]);
    let there_and_back = [1, 2, 3, 2, 1, 0].map(|i: usize| ZOOMS[i]);
    for zoom in there_and_back {
        script.extend([Act::Zoom("step", zoom), Act::Wait(1.0)]);
    }
    script.extend([
        Act::Phase("scroll at 2.93"),
        Act::Zoom("jump", ZOOMS[3]),
        scroll(SPEED, 4.0),
        Act::Phase("fast scroll at 1.5"),
        Act::Zoom("while scrolling", ZOOMS[0]),
        scroll(SPEED * 2.0, 2.5),
        Act::Phase("rapid zoom"),
    ]);
    for (i, zoom) in there_and_back.into_iter().enumerate() {
        let pause = if i % 3 == 2 { 1.26 } else { 0.12 };
        script.extend([Act::Zoom("rapid", zoom), Act::Wait(pause)]);
    }
    script
}

/// Moves in every way that changes tiles and positions in the same frame.
#[cfg(feature = "pixel-check")]
fn check_script() -> VecDeque<Act> {
    let wheel = |distance, every, seconds| Act::Wheel {
        distance,
        every,
        seconds,
    };
    let mut script = VecDeque::from([
        Act::FirstSharp,
        wheel(125.0, 0.05, 3.0),
        wheel(-125.0, 0.02, 1.5),
        Act::Scroll {
            speed: SPEED,
            seconds: 2.0,
        },
    ]);
    for zoom in [150, 200, 110, 67, 33, 100] {
        script.extend([Act::Zoom("step", zoom), wheel(125.0, 0.04, 1.0)]);
    }
    script
}

impl Bench {
    /// Reads the command line; returns no measurement if none is asked for.
    pub fn from_args() -> (Option<Self>, Option<PathBuf>) {
        START.get_or_init(Instant::now);
        let mut path = None;
        let mut script = None;
        for arg in std::env::args_os().skip(1) {
            match arg.to_str() {
                Some("--startup") => script = Some(VecDeque::from([Act::FirstSharp])),
                Some("--bench") => script = Some(full_script()),
                #[cfg(feature = "pixel-check")]
                Some("--check-pixels") => script = Some(check_script()),
                _ => path = Some(PathBuf::from(arg)),
            }
        }
        let bench = script.map(|script| Self {
            script,
            current: None,
            phases: Vec::new(),
            zooms: Vec::new(),
            shown: Shown::default(),
            last_frame: None,
            first_frame: None,
            first_sharp: None,
            visible: None,
            #[cfg(feature = "pixel-check")]
            notches: 0,
        });
        (bench, path)
    }

    /// Hands the measurement to the application; it runs as long as the timer lives.
    pub fn start(self) -> Timer {
        println!("window created after {:.0} ms", since_start());
        with_app(|app| app.bench = Some(self));
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_millis(4), || {
            with_app(tick);
        });
        timer
    }

    /// Notes what the next frame is going to show.
    pub fn shown(&mut self, frame: &Frame, viewport: Rect, uploads: usize) {
        let covered = |x: f64, y: f64, sharp_only: bool| {
            frame
                .tiles
                .iter()
                .any(|t| (t.sharp || !sharp_only) && contains(t.dst, x, y))
        };
        let on_page = |x: f64, y: f64| frame.pages.iter().any(|p| contains(p.rect, x, y));
        let center = viewport.center();
        let white = !frame.complete
            && (0..32 * 18).any(|i| {
                let x = viewport.x + (f64::from(i % 32) + 0.5) * viewport.width / 32.0;
                let y = viewport.y + (f64::from(i / 32) + 0.5) * viewport.height / 18.0;
                on_page(x, y) && !covered(x, y, false)
            });
        self.shown = Shown {
            complete: frame.complete,
            center: !on_page(center.x, center.y) || covered(center.x, center.y, true),
            white,
            // Several updates can go into one frame.
            uploads: self.shown.uploads + uploads,
        };
    }

    /// Notes that a frame has been drawn.
    pub fn after_frame(&mut self) {
        let now = Instant::now();
        self.first_frame.get_or_insert_with(since_start);
        if self.shown.complete {
            self.first_sharp.get_or_insert_with(since_start);
        }
        if let Some(zoom) = self.zooms.last_mut()
            && zoom.sharp.is_none()
        {
            let ms = now.duration_since(zoom.start).as_secs_f64() * 1000.0;
            if self.shown.center {
                zoom.center.get_or_insert(ms);
            }
            zoom.white_frames += usize::from(self.shown.white);
            zoom.sharp = self.shown.complete.then_some(ms);
        }
        if let Some(phase) = self.phases.last_mut() {
            if let Some(last) = self.last_frame {
                let ms = now.duration_since(last).as_secs_f64() * 1000.0;
                phase.frames.push((ms, self.shown.uploads));
            }
            phase.incomplete += usize::from(!self.shown.complete);
        }
        self.shown.uploads = 0;
        self.last_frame = Some(now);
    }

    fn next(&mut self, y: f64) -> Order {
        if self.first_frame.is_some() {
            self.visible.get_or_insert_with(since_start);
        }
        while let Some(&act) = self.script.front() {
            let (start, from) = *self.current.get_or_insert_with(|| (Instant::now(), y));
            let elapsed = start.elapsed().as_secs_f64();
            let order = match act {
                Act::FirstSharp if self.first_sharp.is_none() || self.visible.is_none() => {
                    return Order::Nothing;
                }
                Act::FirstSharp => {
                    self.report_start();
                    None
                }
                Act::Phase(name) => {
                    if self.phases.is_empty() {
                        self.zooms.clear();
                    }
                    self.phases.push(Phase {
                        name,
                        frames: Vec::new(),
                        incomplete: 0,
                    });
                    None
                }
                Act::Zoom(name, zoom) => {
                    self.zooms.push(ZoomEvent {
                        name: format!("{name} to {zoom} %"),
                        start: Instant::now(),
                        center: None,
                        sharp: None,
                        white_frames: 0,
                    });
                    Some(Order::Zoom(zoom))
                }
                Act::Wait(seconds) if elapsed < seconds => return Order::Nothing,
                Act::Scroll { speed, seconds } if elapsed < seconds => {
                    return Order::ScrollTo(from + speed * elapsed);
                }
                #[cfg(feature = "pixel-check")]
                Act::Wheel {
                    distance,
                    every,
                    seconds,
                } if elapsed < seconds => {
                    if elapsed < f64::from(self.notches) * every {
                        return Order::Nothing;
                    }
                    self.notches += 1;
                    return Order::Wheel(distance);
                }
                Act::Wait(_) | Act::Scroll { .. } => None,
                #[cfg(feature = "pixel-check")]
                Act::Wheel { .. } => {
                    self.notches = 0;
                    None
                }
            };
            self.script.pop_front();
            self.current = None;
            if let Some(order) = order {
                return order;
            }
        }
        self.report();
        Order::Quit
    }

    fn report_start(&self) {
        let (working_set, private) = memory();
        println!(
            "START first frame {} | visible {} | first sharp {} | working set {working_set} MB | private {private} MB",
            ms(self.first_frame),
            ms(self.visible),
            ms(self.first_sharp),
        );
    }

    fn report(&self) {
        for p in &self.phases {
            let mut frames = p.frames.clone();
            frames.sort_by(|a, b| a.0.total_cmp(&b.0));
            if frames.is_empty() {
                continue;
            }
            let count = frames.len();
            let at = |q: f64| frames[((count - 1) as f64 * q).round() as usize].0;
            let missed = frames.iter().filter(|f| f.0 > REFRESH * 1.5).count();
            println!(
                "PHASE {}: {:.1} fps | p50 {:.2} | p95 {:.2} | p99 {:.2} | max {:.2} ms | missed {missed} of {count} ({:.1} %) | incomplete {} | uploads max {}",
                p.name,
                count as f64 * 1000.0 / frames.iter().map(|f| f.0).sum::<f64>(),
                at(0.5),
                at(0.95),
                at(0.99),
                at(1.0),
                missed as f64 * 100.0 / count as f64,
                p.incomplete,
                frames.iter().map(|f| f.1).max().unwrap_or(0),
            );
            for (ms, uploads) in frames.iter().rev().take(missed.min(6)) {
                println!("  LONG {ms:.1} ms with {uploads} uploads");
            }
        }
        for z in &self.zooms {
            println!(
                "ZOOM {:<22} | center {:>4} | sharp {:>4} | white frames {}",
                z.name,
                ms(z.center),
                ms(z.sharp),
                z.white_frames,
            );
        }
        let (working_set, private) = memory();
        println!("END working set {working_set} MB | private {private} MB");
    }
}

fn ms(time: Option<f64>) -> String {
    time.map_or("-".into(), |t| format!("{t:.0}"))
}

fn contains(r: Rect, x: f64, y: f64) -> bool {
    x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}

/// Returns working set and private memory in megabytes.
fn memory() -> (usize, usize) {
    memory_stats::memory_stats().map_or((0, 0), |m| (m.physical_mem >> 20, m.virtual_mem >> 20))
}

fn tick(app: &mut App) {
    let y = app.viewer().map_or(0.0, |v| v.viewport().y);
    let Some(bench) = &mut app.bench else {
        return;
    };
    match bench.next(y) {
        Order::Nothing => {}
        Order::Zoom(percent) => app.set_zoom(ZoomMode::Percent(percent), None),
        Order::ScrollTo(to) => app.scroll_by(0.0, to - y, false),
        #[cfg(feature = "pixel-check")]
        Order::Wheel(distance) => app.scroll_by(0.0, distance, true),
        Order::Quit => {
            app.bench = None;
            let _ = slint::quit_event_loop();
        }
    }
    app.redraw();
}
