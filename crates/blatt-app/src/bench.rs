//! Scripted measurements, compiled only with the `bench` feature.
//!
//! ```text
//! blatt --startup [file.pdf]   quit as soon as the first page is sharp, or the window is there
//! blatt --bench file.pdf     scroll and zoom as in docs/spike-gui-3.md
//! blatt --bench-zoom file.pdf   zoom again and again, each time to a new zoom
//! blatt --bench-find file.pdf   search and scroll with matches on screen
//! blatt --bench-search file.pdf   one search after another
//! blatt --bench-type file.pdf   the same, but the first text is typed letter by letter
//! blatt --bench-select file.pdf   select with the mouse, scroll with everything selected, copy it
//! blatt --bench-matches file.pdf   scroll through the list of matches, also while searching
//! blatt --bench-links file.pdf   move the mouse over the links near the end of the document
//! blatt --bench-edit file.pdf   turn pages, undo it, and save copies to the folder for temporary files
//! blatt --bench-mark file.pdf   mark text, recolor and delete it, mark everything, and save copies
//! blatt --bench-note file.pdf   add notes, change, move and delete them, and save copies
//! blatt --bench-form file.pdf   write into the fields of a form letter by letter, and save copies
//! blatt --bench-pages file.pdf   scroll and zoom pairs of pages, turn pages, change the arrangement
//! ```
//!
//! With the feature `pixel-check`, `--check-pixels` runs a script of its own
//! and compares every frame, see [`check`](crate::check).
//!
//! Reading begins where the list of recent files says, but no measurement changes that list
//! or the settings. To measure from the start, point `APPDATA` to a folder of its own.
//!
//! Every refresh is drawn while measuring, so dropped frames show up even
//! when nothing moves. At a fixed refresh rate the intervals hide how much time
//! is left, so the work of the UI thread is measured as well: from preparing a
//! frame until it is drawn, without the wait for the display.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use blatt_pdf::MarkupKind;
use blatt_view::{Arrangement, Rect};
use slint::{Timer, TimerMode};

use crate::app::{App, with_app};
use crate::keys::Command;
use crate::marks::Ink;
use crate::pixels::Frame;
use crate::zoom::ZoomMode;
use crate::{PointedAt, SidebarTab};

static START: OnceLock<Instant> = OnceLock::new();

/// Steps closest to the scales 1.5, 1.875, 2.344 and 2.93 of the spike, where
/// 100 % meant one pixel per point.
const ZOOMS: [u16; 4] = [113, 141, 176, 220];
/// Device pixels per second, as in the spike.
const SPEED: f64 = 3000.0;
/// Seconds between two letters of someone who types briskly.
const LETTER: f64 = 0.15;
/// Zoom steps of `--bench-zoom`, and after how many of them it reports.
const ZOOM_STEPS: (u16, u16) = (48, 12);
/// Seconds to look at the page between two of these steps.
const LOOK: f64 = 0.1;
/// Seconds between two repetitions of a key that is held, the fastest that Windows offers.
const REPEAT: f64 = 1.0 / 30.0;
/// How often the mouse reports a new position between two looks at the script, which
/// makes 1,000 per second.
const MOVES: usize = 4;
/// A page of the pixel test, counted from 0, that is wide, low and not turned, so that all of
/// its link to the web is in view up to 150 %, and still below the mouse at 50 %.
#[cfg(feature = "pixel-check")]
const LINKED_PAGE: u32 = 10;
const REFRESH: f64 = 1000.0 / 120.0;
/// Median interval in milliseconds that no display in use explains. Windows
/// slows down to 30 frames per second while the display is off.
const DISPLAY_OFF: f64 = 25.0;

fn since_start() -> f64 {
    START
        .get()
        .map_or(0.0, |s| s.elapsed().as_secs_f64() * 1000.0)
}

/// One entry of the script.
// The benchmarks alone do not use all of them.
#[cfg_attr(not(feature = "pixel-check"), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
enum Act {
    /// Waits for the first sharp page and reports the start.
    FirstSharp,
    /// Forgets the zooms so far and starts a new phase.
    Phase(&'static str),
    Zoom(&'static str, u16),
    Mode(ZoomMode),
    /// Arranges the pages in another way.
    Arrange(Arrangement),
    /// Presses a key once.
    Press(Command),
    /// Holds a key.
    Hold(Command, f64),
    /// Reports how long the changes since the last report took until everything was sharp, for
    /// changes of the arrangement and keys.
    ChangeReport,
    /// Selects all pages in the thumbnails.
    SelectPages,
    /// Saves the document to another file and reports how long that took.
    Save,
    /// Marks what is selected and reports how long it took until the changed file was there.
    Mark,
    /// Takes a note in hand, puts it there, in shares of the size of the view, and types a text.
    Note((f32, f32), &'static str),
    /// Writes another text on the selected note.
    Rewrite(&'static str),
    /// Ends writing, which changes the document.
    Written,
    /// Goes to the next field of a form that somebody can write in, or to the next one to click.
    Field {
        is_written: bool,
    },
    /// Types a letter there, and waits until it can be seen.
    Letter(char),
    /// Switches the button of a form on or off on which the keyboard is.
    Switch,
    /// Reports how long it took until the letters since the last report could be seen.
    LetterReport,
    /// Waits until everything in view is sharp.
    Sharp,
    /// Reports how long the zooms since the last report took, and the memory.
    ZoomReport,
    Wait(f64),
    Scroll {
        speed: f64,
        seconds: f64,
    },
    /// Turns the mouse wheel by one notch of `distance` pixels every `every` seconds.
    Wheel {
        distance: f64,
        every: f64,
        seconds: f64,
    },
    /// Shows a tab of the sidebar, or hides the sidebar.
    Sidebar(Option<SidebarTab>),
    /// Searches for a text; an empty one ends the search.
    Find(&'static str),
    /// Types a text, which searches anew with every letter.
    Type(&'static str),
    /// Waits for the end of the search and reports how long it took since the last letter.
    Searched,
    /// Moves on by this many matches.
    FindStep(i32),
    /// Scrolls the list in the sidebar smoothly.
    List {
        speed: f64,
        seconds: f64,
    },
    /// Pulls the scroll bar of the list from one end to the other.
    ListBar {
        seconds: f64,
    },
    /// Goes to this share of the list.
    ListTo(f32),
    /// Clicks on this row of the list, counted from the first one in view.
    OpenMatch(usize),
    /// Waits for the text of the rows in view and notes how long that took.
    RowsReady,
    /// Reports how long the rows were without text each time, and what their text takes.
    RowsReport,
    /// Goes to this share of the document.
    GoTo(f64),
    /// Goes to the top of this page, counted from 0.
    Page(u32),
    /// Moves the mouse between two places without pressing its button, as in [`Drag`](Self::Drag),
    /// and measures how long it takes to find out what is there.
    Hover {
        from: (f32, f32),
        to: (f32, f32),
        seconds: f64,
    },
    /// Returns to where the last jump began.
    Back,
    /// Waits for the text that has been asked for and reports how long each time took.
    TextReady,
    /// Drags the mouse between two places, in shares of the size of the view.
    Drag {
        from: (f32, f32),
        to: (f32, f32),
        seconds: f64,
    },
    /// Clicks this many times on the same place, in shares of the size of the view.
    Click((f32, f32), u32),
    SelectAll,
    /// Copies what is selected and reports how long it took.
    Copy,
}

/// What the application has to do next.
enum Order {
    Nothing,
    Zoom(u16),
    Mode(ZoomMode),
    Arrange(Arrangement),
    Run(Command),
    ScrollTo(f64),
    GoTo(f64),
    Page(u32),
    /// Moves the mouse to these places one after another, without its button.
    Hover([(f32, f32); MOVES]),
    Back,
    Wheel(f64),
    Sidebar(Option<SidebarTab>),
    Find(&'static str),
    FindStep(i32),
    /// Scrolls the list by a distance in logical pixels of the mouse wheel.
    List(f32),
    ListTo(f32),
    OpenMatch(usize),
    /// Presses the mouse button at a place, in shares of the size of the view.
    Press((f32, f32)),
    SelectPages,
    Save(PathBuf),
    Note((f32, f32), &'static str),
    Rewrite(&'static str),
    Written,
    Field(bool),
    Letter(char),
    Switch,
    /// Moves the mouse to these places one after another.
    Drag([(f32, f32); MOVES]),
    Release,
    Click((f32, f32), u32),
    SelectAll,
    Copy,
    Quit,
}

struct Phase {
    name: &'static str,
    frames: Vec<FrameCost>,
    incomplete: usize,
    /// Most messages taken in at once, and the longest time that took in milliseconds.
    received: (usize, f64),
    /// Longest time to start a search, which also frees the previous one, in milliseconds.
    find: f64,
    /// How long each look at what is under the mouse took, in microseconds.
    looks: Vec<f64>,
    /// How many of them found a link.
    links: usize,
}

/// What one frame took; times are in milliseconds.
#[derive(Debug, Clone, Copy)]
struct FrameCost {
    /// Time since the previous frame.
    interval: f64,
    /// Time the UI thread spent on the frame.
    work: f64,
    uploads: usize,
}

struct ZoomEvent {
    name: String,
    start: Instant,
    /// When the next frame was drawn.
    next: Option<f64>,
    /// When the changed file was ready to be drawn, if the document has changed.
    revised: Option<f64>,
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
    /// The uppermost page, counted from 1.
    page: Option<u32>,
}

/// State of a measurement.
pub struct Bench {
    script: VecDeque<Act>,
    /// When the current entry began, and the scroll position at that time.
    current: Option<(Instant, f64)>,
    phases: Vec<Phase>,
    zooms: Vec<ZoomEvent>,
    shown: Shown,
    /// When the UI thread began to prepare the current frame.
    frame_start: Option<Instant>,
    last_frame: Option<Instant>,
    first_frame: Option<f64>,
    first_sharp: Option<f64>,
    /// Whether there is a document to wait for.
    has_document: bool,
    /// The uppermost page of the first frame, counted from 1.
    first_page: Option<u32>,
    visible: Option<f64>,
    /// Notches turned or letters typed by the current entry.
    notches: u32,
    /// Start of the search and the time until its first match.
    search: Option<(Instant, Option<f64>)>,
    /// How long the search took, once it is finished.
    search_took: Option<f64>,
    /// When the text was asked for that has not arrived yet.
    text_since: Option<Instant>,
    /// How long it took each time from asking for text until a page of it was there, in milliseconds.
    text_delays: Vec<f64>,
    /// Since when a row of the list is in view without its text.
    rows_since: Option<Instant>,
    /// How long that took each time, in milliseconds.
    row_delays: Vec<f64>,
    /// Most bytes that the text of the rows has taken.
    rows_size: usize,
    copy_finished: bool,
    /// When a letter was typed that cannot be seen yet, and whether the next frame has it.
    letter: Option<(Instant, bool)>,
    /// How long that took each time, in milliseconds.
    letter_delays: Vec<f64>,
    /// What has become of the last save.
    saved: Option<Result<(), String>>,
    /// Private memory before the copy, in megabytes.
    memory_before: usize,
    /// Whether [`check`](crate::check) is to look at every frame of the script.
    #[cfg(feature = "pixel-check")]
    pub checks_pixels: bool,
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

/// Zooms like someone who cannot find the right size: no zoom comes twice, so
/// whatever is kept for each of them piles up.
fn zoom_script() -> VecDeque<Act> {
    let mut script = VecDeque::from([Act::FirstSharp, Act::Phase("many zoom steps")]);
    for step in 1..=ZOOM_STEPS.0 {
        // 37 and 100 have no common factor.
        let zoom = 98 + step * 37 % 100;
        script.extend([Act::Zoom("many", zoom), Act::Sharp, Act::Wait(LOOK)]);
        if step % ZOOM_STEPS.1 == 0 {
            script.push_back(Act::ZoomReport);
        }
    }
    script
}

/// Searches for a rare and for a very common text, and scrolls with the matches on screen.
///
/// The smaller the pages, the more of their matches are on screen at once.
fn find_script() -> VecDeque<Act> {
    let scroll = Act::Scroll {
        speed: SPEED,
        seconds: 2.0,
    };
    // The first frame with highlights comes after the last result.
    let find = |text| [Act::Find(text), Act::Searched, Act::Wait(0.2)];
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(1.0),
        Act::Phase("search for “zoom page”"),
    ]);
    script.extend(find("zoom page"));
    script.extend([Act::Phase("scroll with matches"), scroll]);
    for (zoom, search, scrolling) in [
        (200, "search for “e” at 200 %", "scroll at 200 %"),
        (113, "search for “e” at 113 %", "scroll at 113 %"),
        (75, "search for “e” at 75 %", "scroll at 75 %"),
        (50, "search for “e” at 50 %", "scroll at 50 %"),
        (33, "search for “e” at 33 %", "scroll at 33 %"),
        (25, "search for “e” at 25 %", "scroll at 25 %"),
    ] {
        let zoom = Act::Zoom("before the search", zoom);
        script.extend([Act::Find(""), zoom, Act::Wait(0.3), Act::Phase(search)]);
        script.extend(find("e"));
        script.extend([Act::Phase(scrolling), scroll]);
    }
    script.push_back(Act::Phase("next match at 25 %"));
    for _ in 0..10 {
        script.extend([Act::FindStep(1), Act::Wait(0.1)]);
    }
    script.extend([Act::Phase("type at 25 %"), Act::Type("ent"), Act::Searched]);
    script.extend([Act::Wait(0.2), Act::Phase("zoom steps with matches")]);
    script.extend(find("e"));
    for zoom in [33, 50, 75, 100, 150, 200, 100, 50, 25, 10] {
        script.extend([Act::Zoom("with matches", zoom), Act::Wait(0.3)]);
    }
    script
}

/// Searches one text after another; the first one meets a document nobody has read yet.
fn search_script(first: Act) -> VecDeque<Act> {
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(1.0),
        Act::Phase("first search"),
        first,
        Act::Searched,
        Act::Wait(0.5),
        Act::Phase("further searches"),
    ]);
    for text in ["pro", "page", "of the", "e", "the", "program"] {
        script.extend([Act::Find(text), Act::Searched, Act::Wait(0.3)]);
    }
    script
}

/// Selects with the mouse on dense pages, and scrolls and copies with everything selected.
fn select_script() -> VecDeque<Act> {
    let scroll = |speed| Act::Scroll {
        speed,
        seconds: 2.0,
    };
    let drag = |from, to, seconds| Act::Drag { from, to, seconds };
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(1.0),
        Act::TextReady,
        Act::GoTo(0.5),
        Act::Wait(0.5),
        Act::Phase("scroll without a selection"),
        scroll(SPEED),
        Act::Wait(0.3),
        Act::TextReady,
    ]);
    for (zoom, name) in [
        (113, "drag at 113 %"),
        (50, "drag at 50 %"),
        (25, "drag at 25 %"),
    ] {
        script.extend([
            Act::Zoom("before the drag", zoom),
            Act::Wait(0.3),
            Act::TextReady,
            Act::Phase(name),
            drag((0.3, 0.1), (0.6, 0.9), 1.0),
            drag((0.7, 0.9), (0.3, 0.05), 1.0),
        ]);
    }
    script.extend([
        Act::Zoom("before the drag", ZOOMS[0]),
        Act::Wait(0.3),
        Act::Phase("drag past the edge"),
        drag((0.4, 0.5), (0.4, 1.0), 0.2),
        drag((0.4, 0.9), (0.5, 1.3), 2.0),
        Act::SelectAll,
        Act::Phase("scroll with everything selected"),
        scroll(SPEED),
        Act::Phase("fast scroll with everything selected"),
        scroll(SPEED * 2.0),
    ]);
    for (zoom, name) in [
        (200, "everything selected at 200 %"),
        (50, "everything selected at 50 %"),
        (25, "everything selected at 25 %"),
        (10, "everything selected at 10 %"),
    ] {
        script.extend([
            Act::Zoom("with a selection", zoom),
            Act::Wait(0.3),
            Act::Phase(name),
            scroll(SPEED),
        ]);
    }
    script.extend([
        Act::Zoom("with a selection", ZOOMS[0]),
        Act::Wait(0.3),
        Act::TextReady,
        Act::Phase("copy everything"),
        Act::Copy,
        Act::Wait(0.3),
        Act::Phase("copy everything again while scrolling"),
        Act::Copy,
        scroll(SPEED),
    ]);
    script
}

/// Scrolls through the list of matches in every way, also while the first search goes on.
fn matches_script() -> VecDeque<Act> {
    let list = |speed| Act::List {
        speed,
        seconds: 2.0,
    };
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(1.0),
        Act::Sidebar(Some(SidebarTab::Matches)),
        Act::Wait(0.3),
        Act::Phase("next match while searching"),
        Act::Find("program"),
    ]);
    for _ in 0..12 {
        script.extend([
            Act::FindStep(1),
            Act::Wait(0.05),
            Act::List {
                speed: 1500.0,
                seconds: 0.03,
            },
        ]);
    }
    script.extend([Act::Searched, Act::RowsReady, Act::RowsReport]);
    for (text, [jump, smooth, fast, bar]) in [
        (
            "secretary",
            [
                "jump in the list, “secretary”",
                "scroll it",
                "scroll it fast",
                "pull its bar",
            ],
        ),
        (
            "e",
            [
                "jump in the list, “e”",
                "scroll it, “e”",
                "scroll it fast, “e”",
                "pull its bar, “e”",
            ],
        ),
    ] {
        script.extend([Act::Find(text), Act::Searched, Act::RowsReady]);
        script.extend([Act::Wait(0.2), Act::RowsReport, Act::Phase(jump)]);
        for i in 0..12 {
            // 7 and 12 have no common factor, so these are all over the list.
            let share = (i * 7 % 12) as f32 / 12.0;
            script.extend([Act::ListTo(share), Act::Wait(0.1), Act::RowsReady]);
        }
        script.extend([Act::RowsReport, Act::Phase(smooth), list(800.0)]);
        script.extend([Act::RowsReport, Act::Phase(fast), list(-6000.0)]);
        script.extend([Act::RowsReport, Act::Phase(bar)]);
        script.extend([Act::ListBar { seconds: 2.0 }, Act::RowsReady]);
        script.push_back(Act::RowsReport);
    }
    script.push_back(Act::Phase("next match with the list"));
    for _ in 0..10 {
        script.extend([Act::FindStep(1), Act::Wait(0.1)]);
    }
    script.extend([
        Act::Phase("scroll the document beside the list"),
        Act::Scroll {
            speed: SPEED,
            seconds: 3.0,
        },
    ]);
    script
}

/// Moves the mouse over pages with many links, on its own and while the document scrolls.
///
/// In `irs-p17-2023`, the document of the corpus with the most links, these are the index pages.
fn links_script() -> VecDeque<Act> {
    let hover = |from, to| Act::Hover {
        from,
        to,
        seconds: 1.0,
    };
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(1.0),
        Act::GoTo(0.975),
        Act::Wait(0.5),
    ]);
    for (zoom, name) in [
        (113, "mouse over links at 113 %"),
        (50, "mouse over links at 50 %"),
        (25, "mouse over links at 25 %"),
    ] {
        script.extend([
            Act::Zoom("before the mouse", zoom),
            Act::Wait(0.3),
            Act::TextReady,
            Act::Phase(name),
            hover((0.3, 0.05), (0.4, 0.95)),
            hover((0.45, 0.95), (0.6, 0.05)),
            hover((0.65, 0.05), (0.7, 0.95)),
        ]);
    }
    script.extend([
        Act::Zoom("before scrolling", ZOOMS[0]),
        Act::GoTo(0.9),
        Act::Wait(0.3),
        Act::Phase("scroll with the mouse over the document"),
        Act::Scroll {
            speed: SPEED,
            seconds: 3.0,
        },
    ]);
    script
}

const PAIRS: Arrangement = Arrangement {
    pairs: true,
    cover: false,
    paged: false,
};

const fn paged(arrangement: Arrangement) -> Arrangement {
    Arrangement {
        paged: true,
        ..arrangement
    }
}

const SINGLE: Arrangement = Arrangement {
    pairs: false,
    ..PAIRS
};
const BOOK: Arrangement = Arrangement {
    cover: true,
    ..PAIRS
};

/// Scrolls and zooms with two pages side by side, turns pages, and goes through the arrangements.
fn pages_script() -> VecDeque<Act> {
    let scroll = |speed| Act::Scroll {
        speed,
        seconds: 2.5,
    };
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Arrange(PAIRS),
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(0.7),
        Act::Phase("pairs, scroll at 1.5"),
        scroll(SPEED),
        Act::Phase("pairs, fast scroll at 1.5"),
        scroll(SPEED * 2.0),
        Act::Phase("pairs, zoom steps"),
    ]);
    for i in [1, 2, 3, 2, 1, 0] {
        script.extend([Act::Zoom("pairs", ZOOMS[i]), Act::Sharp, Act::Wait(0.4)]);
    }
    script.extend([
        Act::ZoomReport,
        Act::Mode(ZoomMode::FitWidth),
        Act::Wait(0.3),
        Act::Phase("pairs, scroll at full width"),
        scroll(SPEED),
        Act::Phase("change the arrangement"),
    ]);
    for arrangement in [SINGLE, PAIRS, BOOK, paged(BOOK), paged(SINGLE), SINGLE] {
        script.extend([Act::Arrange(arrangement), Act::Sharp, Act::Wait(0.3)]);
    }
    script.push_back(Act::ChangeReport);
    for (arrangement, zoom, turn, hold) in [
        (
            SINGLE,
            ZoomMode::FitPage,
            "turn whole pages",
            "hold the key, whole pages",
        ),
        (
            PAIRS,
            ZoomMode::FitPage,
            "turn whole pairs",
            "hold the key, whole pairs",
        ),
        (
            SINGLE,
            ZoomMode::Percent(ZOOMS[0]),
            "page down at 1.5",
            "hold page down at 1.5",
        ),
    ] {
        script.extend([
            Act::Arrange(paged(arrangement)),
            Act::Mode(zoom),
            // Page down must not come to the end of the document.
            Act::Press(Command::Start),
            Act::Sharp,
            Act::Wait(0.4),
            Act::ChangeReport,
            Act::Phase(turn),
        ]);
        for _ in 0..20 {
            script.extend([Act::Press(Command::ScreenDown), Act::Sharp, Act::Wait(0.1)]);
        }
        script.extend([
            Act::ChangeReport,
            Act::Phase(hold),
            Act::Hold(Command::ScreenDown, 2.5),
            Act::Sharp,
            Act::ChangeReport,
        ]);
    }
    script
}

/// Turns, deletes and moves a page again and again, then turns all pages, and saves in between.
fn edit_script() -> VecDeque<Act> {
    let turn = [
        Act::Press(Command::RotateRight),
        Act::Sharp,
        Act::Wait(0.15),
    ];
    let undo = [Act::Press(Command::Undo), Act::Sharp, Act::Wait(0.15)];
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::GoTo(0.5),
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(0.7),
        Act::Press(Command::ToggleEditing),
        Act::Sharp,
        Act::Wait(0.7),
        Act::ChangeReport,
        Act::Phase("turn a page"),
    ]);
    script.extend([turn; 12].concat());
    script.extend([Act::ChangeReport, Act::Phase("undo")]);
    script.extend([undo; 11].concat());
    for (name, command) in [
        ("delete a page", Command::DeletePages),
        ("move a page", Command::MovePagesDown),
    ] {
        let change = [Act::Press(command), Act::Sharp, Act::Wait(0.15)];
        script.extend([Act::ChangeReport, Act::Phase(name)]);
        script.extend([change; 9].concat());
        script.extend([Act::ChangeReport, Act::Phase("undo")]);
        script.extend([undo; 9].concat());
    }
    script.extend([Act::ChangeReport, Act::Phase("save")]);
    script.extend([[Act::Save, Act::Wait(0.1)]; 7].concat());
    script.extend([Act::Phase("save without a page")]);
    script.extend([Act::Press(Command::DeletePages), Act::Sharp]);
    script.extend([[Act::Save, Act::Wait(0.4)]; 5].concat());
    script.extend([Act::Press(Command::Undo), Act::Sharp]);
    script.extend([Act::Phase("turn all pages"), Act::SelectPages]);
    script.extend([turn; 5].concat());
    script.extend([
        Act::ChangeReport,
        Act::Save,
        Act::Phase("scroll through turned pages"),
        Act::Scroll {
            speed: SPEED,
            seconds: 3.0,
        },
    ]);
    script
}

/// Marks passages, recolors and deletes them, then marks the whole document, and saves in between.
fn mark_script() -> VecDeque<Act> {
    let pause = [Act::Sharp, Act::Wait(0.15)];
    let press = |command| [&[Act::Press(command)], &pause[..]].concat();
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::GoTo(0.5),
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(0.7),
        Act::Press(Command::ToggleEditing),
        Act::Sharp,
        Act::Wait(0.7),
        Act::ChangeReport,
    ]);
    for (name, kind) in [
        ("highlight", MarkupKind::Highlight),
        ("underline", MarkupKind::Underline),
    ] {
        script.push_back(Act::Phase(name));
        for nth in 0..9 {
            let y = 0.1 + 0.08 * nth as f32;
            script.extend([
                Act::Drag {
                    from: (0.3, y),
                    to: (0.7, y + 0.1),
                    seconds: 0.1,
                },
                Act::Wait(0.1),
            ]);
            script.extend(press(Command::Mark(kind)));
        }
        script.extend([Act::ChangeReport, Act::Phase("another color")]);
        for ink in [Ink::Green, Ink::Blue, Ink::Red, Ink::Yellow, Ink::Green] {
            script.extend(press(Command::PickInk(ink)));
        }
        script.extend([Act::ChangeReport, Act::Phase("delete and undo")]);
        script.extend([press(Command::Delete), press(Command::Undo)].concat());
        script.extend([press(Command::Undo), press(Command::Undo)].concat());
        script.push_back(Act::ChangeReport);
    }
    script.push_back(Act::Phase("save"));
    script.extend([[Act::Save, Act::Wait(0.1)]; 7].concat());
    script.extend([Act::SelectAll, Act::Phase("mark everything"), Act::Mark]);
    script.extend(press(Command::PickInk(Ink::Blue)));
    script.extend([
        Act::Wait(2.0),
        Act::ChangeReport,
        Act::Save,
        Act::Phase("scroll through marked pages"),
        Act::Scroll {
            speed: SPEED,
            seconds: 3.0,
        },
    ]);
    script
}

/// Adds notes, writes another text on one of them, moves, recolors and deletes it, and saves.
fn note_script() -> VecDeque<Act> {
    let pause = [Act::Sharp, Act::Wait(0.15)];
    let then = |act| [&[act], &pause[..]].concat();
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::GoTo(0.5),
        Act::Zoom("start", ZOOMS[0]),
        Act::Wait(0.7),
        Act::Press(Command::ToggleEditing),
        Act::Sharp,
        Act::Wait(0.7),
        Act::ChangeReport,
        Act::Phase("new note"),
    ]);
    for nth in 0..9 {
        let at = (0.35 + 0.03 * nth as f32, 0.1 + 0.08 * nth as f32);
        script.extend([Act::Note(at, "Some words to read"), Act::Wait(0.1)]);
        script.extend(then(Act::Written));
    }
    script.extend([Act::ChangeReport, Act::Phase("another text")]);
    for text in ["One", "Two", "Three", "Four", "Five"] {
        script.extend([Act::Rewrite(text), Act::Wait(0.1)]);
        script.extend(then(Act::Written));
    }
    script.extend([Act::ChangeReport, Act::Phase("move")]);
    for command in [
        Command::LineRight,
        Command::LineUp,
        Command::LineLeft,
        Command::LineUp,
        Command::LineRight,
    ] {
        script.extend(then(Act::Press(command)));
    }
    script.extend([Act::ChangeReport, Act::Phase("another color")]);
    for ink in [Ink::Green, Ink::Blue, Ink::Red, Ink::Yellow, Ink::Green] {
        script.extend(then(Act::Press(Command::PickInk(ink))));
    }
    script.extend([Act::ChangeReport, Act::Phase("delete and undo")]);
    for command in [Command::Delete, Command::Undo, Command::Undo, Command::Undo] {
        script.extend(then(Act::Press(command)));
    }
    script.extend([Act::ChangeReport, Act::Phase("save")]);
    script.extend([[Act::Save, Act::Wait(0.1)]; 7].concat());
    script
}

/// Writes into the fields of a form, switches some buttons, takes it back, and saves.
fn form_script() -> VecDeque<Act> {
    let pause = [Act::Sharp, Act::Wait(0.15)];
    let mut script = VecDeque::from([
        Act::FirstSharp,
        Act::Zoom("start", ZOOMS[0]),
        // Until the form is known.
        Act::Wait(1.5),
        Act::ChangeReport,
        Act::Phase("write into fields"),
    ]);
    for _ in 0..12 {
        script.extend([Act::Field { is_written: true }, Act::Wait(0.1)]);
        script.extend("Eva Lu".chars().map(Act::Letter));
        script.push_back(Act::Written);
        script.extend(pause);
    }
    script.extend([
        Act::LetterReport,
        Act::ChangeReport,
        Act::Phase("switch boxes"),
    ]);
    for _ in 0..9 {
        script.extend([
            Act::Field { is_written: false },
            Act::Wait(0.05),
            Act::Switch,
        ]);
        script.extend(pause);
    }
    script.extend([Act::ChangeReport, Act::Phase("undo")]);
    for _ in 0..9 {
        script.push_back(Act::Press(Command::Undo));
        script.extend(pause);
    }
    script.extend([Act::ChangeReport, Act::Phase("save")]);
    script.extend([[Act::Save, Act::Wait(0.1)]; 7].concat());
    script.extend([
        Act::Phase("scroll through the form"),
        Act::Scroll {
            speed: SPEED / 4.0,
            seconds: 3.0,
        },
    ]);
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
    let list = |speed, seconds| Act::List { speed, seconds };
    let mut script = VecDeque::from([
        Act::FirstSharp,
        wheel(125.0, 0.05, 2.0),
        wheel(-125.0, 0.02, 1.0),
        Act::Scroll {
            speed: SPEED,
            seconds: 1.5,
        },
    ]);
    for zoom in [150, 200, 110, 67, 33, 100] {
        script.extend([Act::Zoom("step", zoom), wheel(125.0, 0.04, 0.7)]);
    }
    script.extend([
        Act::Sidebar(Some(SidebarTab::Thumbnails)),
        wheel(-250.0, 0.03, 1.0),
        Act::Find("the"),
        wheel(250.0, 0.04, 1.0),
    ]);
    for _ in 0..8 {
        script.extend([Act::FindStep(3), Act::Wait(0.1)]);
    }
    script.extend([
        Act::Zoom("with matches", 175),
        wheel(125.0, 0.04, 1.0),
        Act::Find("e"),
        wheel(-250.0, 0.04, 1.0),
        Act::Zoom("with matches", 50),
        wheel(-250.0, 0.04, 1.0),
    ]);
    // Around the zoom where highlights change from elements to images and back.
    for zoom in [67, 90, 50, 25] {
        script.extend([Act::Zoom("with matches", zoom), wheel(125.0, 0.04, 0.4)]);
        for by in [1, 40, -7] {
            script.extend([Act::FindStep(by), Act::Wait(0.05)]);
        }
    }
    script.extend([
        Act::Find("the"),
        Act::Wait(0.2),
        Act::Find("e"),
        Act::Sidebar(Some(SidebarTab::Outline)),
        wheel(125.0, 0.04, 0.5),
        // The list scrolls while the document jumps to a match, and both at once.
        Act::Sidebar(Some(SidebarTab::Matches)),
        Act::Wait(0.2),
        list(500.0, 0.5),
        Act::FindStep(9),
        list(-3000.0, 0.3),
        Act::ListTo(0.7),
        Act::OpenMatch(2),
        Act::Wait(0.1),
        wheel(125.0, 0.04, 0.5),
        Act::Find("line"),
        // The end of the list, and so everything after it, depends on how far the search is.
        Act::Searched,
        Act::ListTo(1.0),
        Act::OpenMatch(1),
        list(-800.0, 0.5),
        Act::Zoom("beside the list", 75),
        wheel(-250.0, 0.04, 0.5),
        Act::Back,
        Act::Wait(0.1),
        Act::Zoom("beside the list", 25),
        Act::Find(""),
        Act::Sidebar(None),
        wheel(125.0, 0.04, 0.5),
    ]);
    // Dragging within the view and past its edges, clicks, and everything together with matches.
    let drag = |from, to, seconds| Act::Drag { from, to, seconds };
    for zoom in [100, 33, 150] {
        script.extend([
            Act::Zoom("with a selection", zoom),
            Act::Wait(0.2),
            drag((0.3, 0.2), (0.6, 0.8), 0.5),
            wheel(125.0, 0.04, 0.4),
            drag((0.7, 0.8), (0.2, 0.1), 0.5),
            drag((0.5, 0.5), (0.5, 1.2), 0.5),
            drag((0.5, 0.5), (0.4, -0.2), 0.5),
            Act::Click((0.4, 0.4), 2),
            Act::Wait(0.1),
            Act::Click((0.45, 0.6), 3),
            Act::Wait(0.1),
        ]);
    }
    script.push_back(Act::SelectAll);
    for (zoom, text) in [(100, ""), (25, "e"), (67, "e"), (100, "the"), (220, "the")] {
        script.extend([
            Act::Zoom("with everything selected", zoom),
            Act::Find(text),
            wheel(-250.0, 0.04, 0.4),
            Act::FindStep(5),
            Act::Wait(0.1),
        ]);
    }
    script.extend([drag((0.3, 0.2), (0.6, 0.8), 0.5), Act::Find("")]);
    // Every arrangement, with matches and a selection, and changes in the middle of a movement.
    script.push_back(Act::Find("the"));
    for (arrangement, zoom) in [
        (PAIRS, ZoomMode::FitWidth),
        (paged(PAIRS), ZoomMode::FitPage),
        (paged(BOOK), ZoomMode::FitWidth),
        (BOOK, ZoomMode::Percent(150)),
        (paged(SINGLE), ZoomMode::Percent(110)),
        (SINGLE, ZoomMode::FitWidth),
        (BOOK, ZoomMode::FitPage),
        (paged(SINGLE), ZoomMode::FitPage),
    ] {
        script.extend([
            wheel(125.0, 0.04, 0.1),
            Act::Arrange(arrangement),
            Act::Wait(0.1),
            Act::Mode(zoom),
            wheel(125.0, 0.04, 0.2),
            Act::Hold(Command::ScreenDown, 0.15),
            Act::Hold(Command::LineRight, 0.1),
            drag((0.2, 0.3), (0.8, 0.9), 0.3),
            Act::FindStep(3),
            Act::Wait(0.05),
            Act::Hold(Command::ScreenUp, 0.1),
        ]);
    }
    script.extend([Act::Arrange(SINGLE), Act::Find("")]);
    // Pages turn, with highlights on them, while they are scrolled and zoomed.
    script.extend([
        Act::Find("the"),
        Act::SelectAll,
        Act::Press(Command::ToggleEditing),
        Act::Wait(0.3),
    ]);
    for (zoom, by) in [
        (100, Command::RotateRight),
        (50, Command::RotateLeft),
        (150, Command::RotateRight),
        (67, Command::RotateRight),
    ] {
        script.extend([
            Act::Zoom("with turned pages", zoom),
            Act::Wait(0.1),
            Act::Press(by),
            Act::Wait(0.1),
            Act::Press(by),
            wheel(125.0, 0.04, 0.3),
            Act::Press(Command::Undo),
            Act::Zoom("while turning", zoom + 20),
            wheel(-125.0, 0.04, 0.3),
            Act::FindStep(4),
            Act::Press(by),
            Act::Wait(0.1),
        ]);
    }
    // The pages take their pictures, matches and selected text along to other places.
    for zoom in [100, 33, 67] {
        script.extend([
            Act::Zoom("with pages that come and go", zoom),
            Act::Wait(0.1),
        ]);
        for command in [
            Command::DeletePages,
            Command::MovePagesDown,
            Command::MovePagesDown,
            Command::RotateRight,
            Command::DeletePages,
            Command::Undo,
            Command::MovePagesUp,
            Command::DeletePages,
        ] {
            script.extend([
                Act::Press(command),
                wheel(125.0, 0.04, 0.2),
                Act::FindStep(1),
                Act::Wait(0.05),
            ]);
        }
        script.extend([Act::Hold(Command::Undo, 0.4), Act::Hold(Command::Redo, 0.2)]);
        script.extend([
            Act::Hold(Command::DeletePages, 0.2),
            wheel(-250.0, 0.04, 0.3),
        ]);
        script.extend([Act::Hold(Command::Undo, 0.5), Act::Wait(0.1)]);
    }
    // Everything is marked, which is selected until then, and passages with the tool in hand.
    let mark = |kind| Act::Press(Command::Mark(kind));
    script.extend([
        mark(MarkupKind::Highlight),
        Act::Wait(0.5),
        Act::Press(Command::PickInk(Ink::Green)),
        wheel(125.0, 0.04, 0.4),
        Act::Press(Command::Undo),
        Act::Press(Command::Undo),
        mark(MarkupKind::Highlight),
    ]);
    for (zoom, kind) in [
        (100, MarkupKind::Underline),
        (33, MarkupKind::StrikeOut),
        (150, MarkupKind::Highlight),
        (67, MarkupKind::Highlight),
    ] {
        script.extend([
            Act::Zoom("with markings", zoom),
            Act::Wait(0.1),
            drag((0.2, 0.2), (0.7, 0.5), 0.2),
            drag((0.8, 0.9), (0.4, 0.6), 0.2),
            Act::Press(Command::PickInk(Ink::Blue)),
            drag((0.3, 0.3), (0.6, 0.8), 0.2),
            wheel(125.0, 0.04, 0.3),
            Act::Click((0.4, 0.4), 2),
            Act::Wait(0.1),
            Act::Click((0.45, 0.6), 3),
            Act::Press(Command::RotateRight),
            wheel(-125.0, 0.04, 0.3),
            Act::Press(Command::PreviousMark),
            Act::Wait(0.1),
            Act::Press(Command::PickInk(Ink::Red)),
            Act::Wait(0.05),
            Act::Press(Command::Delete),
            Act::FindStep(1),
            Act::Press(Command::NextMark),
            wheel(125.0, 0.04, 0.2),
            Act::Hold(Command::Undo, 0.2),
            mark(kind),
        ]);
    }
    script.push_back(Act::Hold(Command::Undo, 0.7));
    // Notes come, go and move, with the card beside them and a sign that is not on the page yet.
    for zoom in [100, 33, 150, 67] {
        script.extend([
            Act::Zoom("with notes", zoom),
            Act::Wait(0.1),
            Act::Note((0.5, 0.4), "A note"),
            Act::Wait(0.1),
            Act::Written,
            Act::Wait(0.1),
            drag((0.5, 0.4), (0.3, 0.7), 0.3),
            Act::Hold(Command::LineRight, 0.2),
            wheel(125.0, 0.04, 0.2),
            Act::Note((0.45, 0.5), "Another one"),
            wheel(-125.0, 0.04, 0.3),
            Act::Zoom("while writing", zoom + 20),
            Act::Wait(0.1),
            Act::Press(Command::RotateRight),
            wheel(125.0, 0.04, 0.2),
            Act::Press(Command::PreviousMark),
            Act::Wait(0.1),
            Act::Press(Command::NextMark),
            Act::Rewrite("With another text"),
            Act::Written,
            Act::Press(Command::Delete),
            wheel(125.0, 0.04, 0.2),
            Act::Hold(Command::Undo, 0.2),
        ]);
    }
    // Fields are filled in, while the view and the pages change.
    for zoom in [100, 150, 67] {
        script.extend([
            Act::Zoom("with fields", zoom),
            Act::Wait(0.1),
            Act::Field { is_written: true },
            Act::Letter('a'),
            Act::Letter('b'),
            wheel(30.0, 0.04, 0.2),
            Act::Letter('c'),
            Act::Zoom("while writing", zoom + 20),
            Act::Letter('d'),
            Act::Wait(0.1),
            Act::Field { is_written: false },
            Act::Switch,
            Act::Wait(0.1),
            Act::Field { is_written: true },
            Act::Letter('e'),
            Act::Press(Command::RotateRight),
            Act::Field { is_written: true },
            Act::Letter('f'),
            Act::Written,
            wheel(-125.0, 0.04, 0.2),
            Act::Hold(Command::Undo, 0.2),
        ]);
    }
    script.extend([Act::Hold(Command::Undo, 0.7), Act::SelectAll]);
    script.push_back(Act::SelectPages);
    for command in [Command::RotateRight, Command::RotateLeft, Command::Undo] {
        script.extend([Act::Press(command), wheel(250.0, 0.04, 0.4)]);
    }
    script.extend([Act::Hold(Command::Undo, 1.0), Act::Hold(Command::Redo, 0.3)]);
    script.extend([Act::Hold(Command::Undo, 0.5), Act::Wait(0.2)]);
    script.extend([Act::Press(Command::ToggleEditing), Act::Find("")]);
    script.extend([Act::Sidebar(None), Act::Wait(0.2)]);
    // The label with the target of a link comes and goes, and clicks on links jump.
    let hover = |from, to| Act::Hover {
        from,
        to,
        // Long enough for a display with 60 Hz to show the label in enough frames.
        seconds: 1.2,
    };
    for zoom in [100, 50, 150] {
        script.extend([
            Act::Zoom("with links", zoom),
            // Where the steps before end depends on the display. From the top of this page, a
            // link to the web is in the way of the mouse at each of these zooms.
            Act::Page(LINKED_PAGE),
            Act::Wait(0.3),
            hover((0.3, 0.02), (0.3, 0.98)),
            hover((0.7, 0.98), (0.7, 0.02)),
            wheel(125.0, 0.04, 0.5),
            Act::Wait(0.3),
        ]);
        for y in [0.3, 0.5, 0.7] {
            script.extend([
                Act::Click((0.45, y), 1),
                // Longer than between the clicks of a double click.
                Act::Wait(0.6),
                Act::Back,
                Act::Wait(0.1),
            ]);
        }
    }
    script
}

impl Bench {
    /// Reads the command line; returns no measurement if none is asked for.
    pub fn from_args() -> (Option<Self>, Option<PathBuf>) {
        START.get_or_init(Instant::now);
        let mut path = None;
        let mut script = None;
        #[cfg(feature = "pixel-check")]
        let mut checks_pixels = false;
        for arg in std::env::args_os().skip(1) {
            match arg.to_str() {
                Some("--startup") => script = Some(VecDeque::from([Act::FirstSharp])),
                Some("--bench") => script = Some(full_script()),
                Some("--bench-zoom") => script = Some(zoom_script()),
                Some("--bench-find") => script = Some(find_script()),
                Some("--bench-search") => script = Some(search_script(Act::Find("program"))),
                Some("--bench-select") => script = Some(select_script()),
                Some("--bench-matches") => script = Some(matches_script()),
                Some("--bench-links") => script = Some(links_script()),
                Some("--bench-edit") => script = Some(edit_script()),
                Some("--bench-mark") => script = Some(mark_script()),
                Some("--bench-note") => script = Some(note_script()),
                Some("--bench-form") => script = Some(form_script()),
                Some("--bench-pages") => script = Some(pages_script()),
                Some("--bench-type") => script = Some(search_script(Act::Type("program"))),
                #[cfg(feature = "pixel-check")]
                Some("--check-pixels") => {
                    script = Some(check_script());
                    checks_pixels = true;
                }
                _ => path = Some(PathBuf::from(arg)),
            }
        }
        let bench = script.map(|script| Self {
            script,
            current: None,
            phases: Vec::new(),
            zooms: Vec::new(),
            shown: Shown::default(),
            frame_start: None,
            last_frame: None,
            first_frame: None,
            first_sharp: None,
            has_document: path.is_some(),
            first_page: None,
            visible: None,
            notches: 0,
            search: None,
            search_took: None,
            text_since: None,
            text_delays: Vec::new(),
            rows_since: None,
            row_delays: Vec::new(),
            rows_size: 0,
            copy_finished: false,
            letter: None,
            letter_delays: Vec::new(),
            saved: None,
            memory_before: 0,
            #[cfg(feature = "pixel-check")]
            checks_pixels,
        });
        (bench, path)
    }

    /// Hands the measurement to the application; it runs as long as the timer lives.
    pub fn start(self) -> Timer {
        println!("window created after {:.0} ms", since_start());
        with_app(|app| {
            app.bench = Some(self);
            app.spare_clipboard();
        });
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
            page: frame.pages.first().map(|page| page.index + 1),
        };
    }

    /// Notes that the UI thread begins to prepare a frame.
    pub fn before_frame(&mut self) {
        self.frame_start = Some(Instant::now());
    }

    /// Notes that a frame has been drawn.
    pub fn after_frame(&mut self) {
        let now = Instant::now();
        let work = self.frame_start.take().map(|start| now - start);
        if self.first_frame.is_none() {
            self.first_frame = Some(since_start());
            self.first_page = self.shown.page;
        }
        if self.shown.complete {
            self.first_sharp.get_or_insert_with(since_start);
        }
        if let Some(zoom) = self.zooms.last_mut()
            && zoom.sharp.is_none()
        {
            let ms = now.duration_since(zoom.start).as_secs_f64() * 1000.0;
            zoom.next.get_or_insert(ms);
            if self.shown.center {
                zoom.center.get_or_insert(ms);
            }
            zoom.white_frames += usize::from(self.shown.white);
            zoom.sharp = self.shown.complete.then_some(ms);
        }
        if let Some(phase) = self.phases.last_mut() {
            if let (Some(last), Some(work)) = (self.last_frame, work) {
                phase.frames.push(FrameCost {
                    interval: now.duration_since(last).as_secs_f64() * 1000.0,
                    work: work.as_secs_f64() * 1000.0,
                    uploads: self.shown.uploads,
                });
            }
            phase.incomplete += usize::from(!self.shown.complete);
        }
        if let Some((start, _)) = self.letter.take_if(|(_, is_there)| *is_there) {
            let ms = now.duration_since(start).as_secs_f64() * 1000.0;
            self.letter_delays.push(ms);
        }
        self.shown.uploads = 0;
        self.last_frame = Some(now);
    }

    /// Notes that the UI thread took in `messages` since `start`.
    pub fn received(&mut self, messages: usize, start: Instant) {
        if let Some(Phase { received, .. }) = self.phases.last_mut() {
            received.0 = received.0.max(messages);
            received.1 = received.1.max(start.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Notes how far the search has come.
    pub fn searched(&mut self, has_match: bool, finished: bool) {
        let Some((start, first)) = &mut self.search else {
            return;
        };
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        if has_match {
            first.get_or_insert(elapsed);
        }
        if finished {
            self.search_took.get_or_insert(elapsed);
        } else {
            self.search_took = None;
        }
    }

    /// Notes that the text of a page has been asked for.
    pub fn text_wanted(&mut self) {
        self.text_since.get_or_insert_with(Instant::now);
    }

    /// Notes that the text of a page is there.
    pub fn text_arrived(&mut self) {
        if let Some(since) = self.text_since.take() {
            self.text_delays
                .push(since.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Notes whether a row of the list is in view without its text, and what all text takes.
    pub fn rows_shown(&mut self, is_waiting: bool, size: usize) {
        self.rows_size = self.rows_size.max(size);
        if is_waiting {
            self.rows_since.get_or_insert_with(Instant::now);
        } else if let Some(since) = self.rows_since.take() {
            self.row_delays.push(since.elapsed().as_secs_f64() * 1000.0);
        }
    }

    /// Notes that the changed file is ready to be drawn.
    pub fn revised(&mut self) {
        if let Some(change) = self.zooms.last_mut() {
            let elapsed = change.start.elapsed().as_secs_f64() * 1000.0;
            change.revised.get_or_insert(elapsed);
        }
    }

    /// Notes that the next frame shows the field as it is now.
    pub fn field_drawn(&mut self) {
        if let Some((_, is_there)) = &mut self.letter {
            *is_there = true;
        }
    }

    /// Notes that a save has ended, with the reason if it has failed.
    pub fn saved(&mut self, error: Option<String>) {
        self.saved = Some(error.map_or(Ok(()), Err));
    }

    /// Notes that a copy is in the clipboard, or has failed.
    pub fn copied(&mut self) {
        self.copy_finished = true;
    }

    fn next(&mut self, y: f64) -> Order {
        if self.first_frame.is_some() {
            self.visible.get_or_insert_with(since_start);
        }
        while let Some(&act) = self.script.front() {
            let (start, from) = *self.current.get_or_insert_with(|| (Instant::now(), y));
            let elapsed = start.elapsed().as_secs_f64();
            let order = match act {
                Act::FirstSharp
                    if self.visible.is_none()
                        || self.has_document && self.first_sharp.is_none() =>
                {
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
                        received: (0, 0.0),
                        find: 0.0,
                        looks: Vec::new(),
                        links: 0,
                    });
                    None
                }
                Act::Zoom(name, zoom) => {
                    self.changed(format!("{name} to {zoom} %"));
                    Some(Order::Zoom(zoom))
                }
                Act::Mode(mode) => {
                    self.changed(format!("{mode:?}"));
                    Some(Order::Mode(mode))
                }
                Act::Arrange(arrangement) => {
                    self.changed("arrange".into());
                    Some(Order::Arrange(arrangement))
                }
                Act::Press(command) => {
                    self.changed("key".into());
                    Some(Order::Run(command))
                }
                Act::Hold(command, seconds) if elapsed < seconds => {
                    if elapsed < f64::from(self.notches) * REPEAT {
                        return Order::Nothing;
                    }
                    self.notches += 1;
                    self.changed("held key".into());
                    return Order::Run(command);
                }
                Act::Hold(..) => {
                    self.notches = 0;
                    None
                }
                Act::ChangeReport => {
                    self.report_changes();
                    None
                }
                Act::Sharp if self.zooms.last().is_some_and(|z| z.sharp.is_none()) => {
                    return Order::Nothing;
                }
                Act::Sharp => None,
                Act::ZoomReport => {
                    self.report_zooms();
                    None
                }
                Act::Wait(seconds) if elapsed < seconds => return Order::Nothing,
                Act::Scroll { speed, seconds } if elapsed < seconds => {
                    return Order::ScrollTo(from + speed * elapsed);
                }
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
                Act::Sidebar(tab) => Some(Order::Sidebar(tab)),
                Act::Find(text) => {
                    self.search = Some((Instant::now(), None));
                    Some(Order::Find(text))
                }
                Act::Type(text) if (self.notches as usize) < text.len() => {
                    if elapsed < f64::from(self.notches) * LETTER {
                        return Order::Nothing;
                    }
                    self.notches += 1;
                    self.search = Some((Instant::now(), None));
                    return Order::Find(&text[..self.notches as usize]);
                }
                Act::Searched if self.search_took.is_none() => return Order::Nothing,
                Act::Searched => {
                    let first = self.search.take().and_then(|(_, first)| first);
                    println!(
                        "SEARCH first match {} | all pages {} ms | private {} MB",
                        ms(first),
                        ms(self.search_took.take()),
                        memory().1
                    );
                    None
                }
                Act::FindStep(by) => Some(Order::FindStep(by)),
                Act::List { speed, seconds } if elapsed < seconds => {
                    self.notches += 1;
                    let ticks = f64::from(self.notches) * 0.004;
                    // One tick every 4 ms, or fewer if the UI thread is late.
                    let behind = (elapsed - ticks).max(0.0);
                    self.notches += (behind / 0.004) as u32;
                    return Order::List((speed * (0.004 + behind)) as f32);
                }
                Act::ListBar { seconds } if elapsed < seconds => {
                    return Order::ListTo((elapsed / seconds) as f32);
                }
                Act::List { .. } | Act::ListBar { .. } => {
                    self.notches = 0;
                    None
                }
                Act::ListTo(share) => Some(Order::ListTo(share)),
                Act::OpenMatch(nth) => Some(Order::OpenMatch(nth)),
                Act::RowsReady if self.rows_since.is_some() => return Order::Nothing,
                Act::RowsReady => None,
                Act::RowsReport => {
                    let delays = Spread::of(std::mem::take(&mut self.row_delays).into_iter());
                    if !delays.0.is_empty() {
                        println!(
                            "ROWS {}: {} times without text for p50 {:.1} | max {:.1} ms | text of rows {} KB | private {} MB",
                            self.phases.last().map_or("", |phase| phase.name),
                            delays.0.len(),
                            delays.at(0.5),
                            delays.at(1.0),
                            self.rows_size >> 10,
                            memory().1
                        );
                    }
                    None
                }
                Act::GoTo(share) => Some(Order::GoTo(share)),
                Act::Page(page) => Some(Order::Page(page)),
                Act::Back => Some(Order::Back),
                Act::TextReady if self.text_since.is_some() => return Order::Nothing,
                Act::TextReady => {
                    let delays = Spread::of(std::mem::take(&mut self.text_delays).into_iter());
                    if !delays.0.is_empty() {
                        println!(
                            "TEXT {} times after p50 {:.1} | max {:.1} ms",
                            delays.0.len(),
                            delays.at(0.5),
                            delays.at(1.0)
                        );
                    }
                    None
                }
                Act::Drag { from, to, seconds } if elapsed < seconds => {
                    self.notches += 1;
                    if self.notches == 1 {
                        return Order::Press(from);
                    }
                    return Order::Drag(moves(from, to, elapsed, seconds));
                }
                Act::Hover { from, to, seconds } if elapsed < seconds => {
                    return Order::Hover(moves(from, to, elapsed, seconds));
                }
                Act::Hover { .. } => None,
                Act::Drag { .. } => {
                    self.notches = 0;
                    Some(Order::Release)
                }
                Act::Click(at, count) => Some(Order::Click(at, count)),
                Act::SelectAll => Some(Order::SelectAll),
                Act::SelectPages => Some(Order::SelectPages),
                Act::Mark if self.notches == 0 => {
                    self.notches = 1;
                    self.changed("everything".into());
                    return Order::Run(Command::Mark(MarkupKind::Highlight));
                }
                Act::Mark if self.zooms.last().is_some_and(|z| z.revised.is_none()) => {
                    return Order::Nothing;
                }
                Act::Mark => {
                    self.notches = 0;
                    println!(
                        "MARK {:.0} ms | private {} MB",
                        elapsed * 1000.0,
                        memory().1
                    );
                    None
                }
                Act::Note(at, text) => Some(Order::Note(at, text)),
                Act::Rewrite(text) => Some(Order::Rewrite(text)),
                Act::Written => {
                    self.changed("note".into());
                    Some(Order::Written)
                }
                Act::Field { is_written } => Some(Order::Field(is_written)),
                Act::Letter(c) if self.notches == 0 => {
                    self.notches = 1;
                    self.letter = Some((Instant::now(), false));
                    return Order::Letter(c);
                }
                Act::Letter(_) if self.letter.is_some() => return Order::Nothing,
                Act::Letter(_) => {
                    self.notches = 0;
                    None
                }
                Act::Switch => {
                    self.changed("button".into());
                    Some(Order::Switch)
                }
                Act::LetterReport => {
                    let delays = Spread::of(std::mem::take(&mut self.letter_delays).into_iter());
                    if !delays.0.is_empty() {
                        println!(
                            "LETTERS {} shown after p50 {:.1} | p90 {:.1} | max {:.1} ms",
                            delays.0.len(),
                            delays.at(0.5),
                            delays.at(0.9),
                            delays.at(1.0)
                        );
                    }
                    None
                }
                Act::Save if self.notches == 0 => {
                    self.notches = 1;
                    self.saved = None;
                    let name = format!("blatt-bench-{}.pdf", std::process::id());
                    return Order::Save(std::env::temp_dir().join(name));
                }
                Act::Save if self.saved.is_none() => return Order::Nothing,
                Act::Save => {
                    self.notches = 0;
                    let result = self.saved.take();
                    println!(
                        "SAVE {:.0} ms, {result:?} | private {} MB",
                        elapsed * 1000.0,
                        memory().1
                    );
                    None
                }
                Act::Copy if self.notches == 0 => {
                    self.notches = 1;
                    self.copy_finished = false;
                    self.memory_before = memory().1;
                    return Order::Copy;
                }
                Act::Copy if !self.copy_finished => return Order::Nothing,
                Act::Copy => {
                    self.notches = 0;
                    println!(
                        "COPY {:.0} ms, without the clipboard | private {} MB before, {} MB after",
                        elapsed * 1000.0,
                        self.memory_before,
                        memory().1
                    );
                    None
                }
                Act::Wheel { .. } | Act::Type(_) => {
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
            "START first frame {} | visible {} | first sharp {} | working set {working_set} MB | private {private} MB | first page {}",
            ms(self.first_frame),
            ms(self.visible),
            ms(self.first_sharp),
            self.first_page.unwrap_or(0),
        );
    }

    /// Notes a change that needs other tiles.
    fn changed(&mut self, name: String) {
        self.zooms.push(ZoomEvent {
            name,
            start: Instant::now(),
            next: None,
            revised: None,
            center: None,
            sharp: None,
            white_frames: 0,
        });
    }

    fn report_changes(&mut self) {
        let sharp = Spread::of(self.zooms.iter().filter_map(|z| z.sharp));
        if !sharp.0.is_empty() {
            println!(
                "CHANGES {}: {} | sharp {} | after p50 {:.1} | p90 {:.1} | max {:.1} ms | with white {} | private {} MB",
                self.phases.last().map_or("", |phase| phase.name),
                self.zooms.len(),
                sharp.0.len(),
                sharp.at(0.5),
                sharp.at(0.9),
                sharp.at(1.0),
                self.zooms.iter().filter(|z| z.white_frames > 0).count(),
                memory().1
            );
        }
        for (what, times) in [
            (
                "next frame",
                Spread::of(self.zooms.iter().filter_map(|z| z.next)),
            ),
            (
                "changed file",
                Spread::of(self.zooms.iter().filter_map(|z| z.revised)),
            ),
        ] {
            if !times.0.is_empty() {
                println!(
                    "  {what} after p50 {:.1} | max {:.1} ms",
                    times.at(0.5),
                    times.at(1.0)
                );
            }
        }
        self.zooms.clear();
    }

    fn report_zooms(&mut self) {
        let sharp = Spread::of(self.zooms.iter().filter_map(|z| z.sharp));
        let white = self.zooms.iter().filter(|z| z.white_frames > 0).count();
        let (working_set, private) = memory();
        println!(
            "ZOOMS sharp p50 {:.0} | max {:.0} ms | with white {white} | working set {working_set} MB | private {private} MB",
            sharp.at(0.5),
            sharp.at(1.0),
        );
        self.zooms.clear();
    }

    fn report(&self) {
        for p in &self.phases {
            let mut frames = p.frames.clone();
            frames.sort_by(|a, b| a.interval.total_cmp(&b.interval));
            if frames.is_empty() {
                continue;
            }
            let count = frames.len();
            let intervals = Spread::of(frames.iter().map(|f| f.interval));
            let work = Spread::of(frames.iter().map(|f| f.work));
            let missed = frames.iter().filter(|f| f.interval > REFRESH * 1.5).count();
            println!(
                "PHASE {}: {:.1} fps | p50 {:.2} | p95 {:.2} | p99 {:.2} | max {:.2} ms | missed {missed} of {count} ({:.1} %) | incomplete {} | uploads max {}",
                p.name,
                1000.0 / intervals.mean(),
                intervals.at(0.5),
                intervals.at(0.95),
                intervals.at(0.99),
                intervals.at(1.0),
                missed as f64 * 100.0 / count as f64,
                p.incomplete,
                frames.iter().map(|f| f.uploads).max().unwrap_or(0),
            );
            println!(
                "  WORK mean {:.2} | p99 {:.2} | max {:.2} ms",
                work.mean(),
                work.at(0.99),
                work.at(1.0),
            );
            println!(
                "  RECEIVE max {:.2} ms | most messages {} | FIND max {:.2} ms",
                p.received.1, p.received.0, p.find
            );
            if !p.looks.is_empty() {
                let looks = Spread::of(p.looks.iter().copied());
                println!(
                    "  LOOK mean {:.2} | p99 {:.2} | max {:.2} µs | {} of {} on links",
                    looks.mean(),
                    looks.at(0.99),
                    looks.at(1.0),
                    p.links,
                    p.looks.len()
                );
            }
            for f in frames.iter().rev().take(missed.min(6)) {
                println!(
                    "  LONG {:.1} ms with {:.1} ms work and {} uploads",
                    f.interval, f.work, f.uploads
                );
            }
        }
        let intervals = self.phases.iter().flat_map(|p| &p.frames);
        if let Some(median) = suspicious_median(intervals.map(|f| f.interval)) {
            println!(
                "WARNING median interval {median:.1} ms: the display is probably off or the window hidden, so these numbers are useless"
            );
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

/// Returns where a mouse is that takes `seconds` between two places, now and in the next
/// milliseconds.
fn moves(from: (f32, f32), to: (f32, f32), elapsed: f64, seconds: f64) -> [(f32, f32); MOVES] {
    std::array::from_fn(|step| {
        let ahead = step as f64 / 1000.0;
        let share = ((elapsed + ahead) / seconds).min(1.0) as f32;
        let part = |a: f32, b: f32| a + (b - a) * share;
        (part(from.0, to.0), part(from.1, to.1))
    })
}

/// Measured values in ascending order; never empty.
struct Spread(Vec<f64>);

impl Spread {
    fn of(values: impl Iterator<Item = f64>) -> Self {
        let mut values: Vec<f64> = values.collect();
        values.sort_by(f64::total_cmp);
        Self(values)
    }

    fn mean(&self) -> f64 {
        self.0.iter().sum::<f64>() / self.0.len() as f64
    }

    /// Returns the value that the share `q` of all values does not exceed.
    fn at(&self, q: f64) -> f64 {
        self.0[((self.0.len() - 1) as f64 * q).round() as usize]
    }
}

/// Returns the median frame interval if it is too long for a display that is on.
fn suspicious_median(intervals: impl Iterator<Item = f64>) -> Option<f64> {
    let intervals = Spread::of(intervals);
    if intervals.0.is_empty() {
        return None;
    }
    Some(intervals.at(0.5)).filter(|&median| median > DISPLAY_OFF)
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
        Order::GoTo(share) => {
            let height = app.viewer().map_or(0.0, |v| v.layout().height());
            app.scroll_by(0.0, height * share - y, false);
        }
        Order::Page(page) => app.jump_to_page(page),
        Order::Hover(places) => {
            for at in places {
                let at = app.in_view(at);
                let start = Instant::now();
                let found = app.pointed_at(at);
                app.hover(at);
                let took = start.elapsed().as_secs_f64() * 1e6;
                if let Some(phase) = app.bench.as_mut().and_then(|b| b.phases.last_mut()) {
                    phase.looks.push(took);
                    phase.links += usize::from(found == PointedAt::Link);
                }
            }
        }
        Order::Mode(mode) => app.set_zoom(mode, None),
        Order::Arrange(arrangement) => app.rearrange(arrangement),
        Order::Run(command) => app.run(command),
        Order::Back => app.run(Command::Back),
        Order::Wheel(distance) => app.scroll_or_turn(distance, true),
        Order::Sidebar(tab) => app.open_sidebar(tab),
        Order::Find(text) => {
            let start = Instant::now();
            app.find(text);
            let took = start.elapsed().as_secs_f64() * 1000.0;
            if let Some(phase) = app.bench.as_mut().and_then(|b| b.phases.last_mut()) {
                phase.find = phase.find.max(took);
            }
        }
        Order::FindStep(by) => app.find_step(by),
        Order::List(distance) => app.list_wheel(-distance),
        Order::ListTo(share) => app.list_scroll_bar(share),
        Order::OpenMatch(nth) => app.open_nth_match(nth),
        Order::Press(at) => app.press(app.in_view(at), false, false),
        Order::Drag(places) => {
            for at in places {
                app.drag(app.in_view(at));
            }
        }
        Order::Release => app.release(),
        Order::Click(at, count) => {
            for _ in 0..count {
                app.press(app.in_view(at), false, false);
                app.release();
            }
        }
        Order::Note(at, text) => {
            app.run(Command::TakeNote);
            app.press(app.in_view(at), false, false);
            app.release();
            app.typed(text);
        }
        Order::Rewrite(text) => {
            app.run(Command::Write);
            app.typed(text);
        }
        Order::Written => app.finish_writing(),
        Order::Field(is_written) => app.step_to_kind(is_written),
        Order::Letter(c) => {
            let is_there = app.type_letter(c);
            if let Some(bench) = app.bench.as_mut().filter(|_| !is_there) {
                bench.letter = None;
            }
        }
        Order::Switch => {
            app.field_key(" ", false, false, false);
        }
        Order::SelectAll => app.run(Command::SelectAll),
        Order::SelectPages => app.select_all_pages(),
        Order::Save(path) => app.save_to(path),
        Order::Copy => app.run(Command::Copy),
        Order::Quit => {
            app.bench = None;
            let _ = slint::quit_event_loop();
        }
    }
    app.redraw();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_does_not_depend_on_the_order() {
        let spread = Spread::of([4.0, 1.0, 10.0, 3.0, 2.0].into_iter());
        assert_eq!((spread.at(0.5), spread.at(1.0)), (3.0, 10.0));
        assert_eq!(spread.mean(), 4.0);
    }

    #[test]
    fn only_a_display_that_is_off_is_suspicious() {
        let run = |interval: f64| {
            let one_long_frame = std::iter::once(500.0);
            suspicious_median(one_long_frame.chain(std::iter::repeat_n(interval, 99)))
        };
        assert_eq!(run(1000.0 / 120.0), None);
        assert_eq!(run(1000.0 / 60.0), None);
        assert_eq!(run(33.3), Some(33.3));
        assert_eq!(suspicious_median(std::iter::empty()), None);
    }
}
