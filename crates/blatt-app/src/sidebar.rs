//! Shows the outline in the sidebar.
//!
//! Only the rows in view exist in the window, so that documents with
//! thousands of headings cost no more than short ones.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use blatt_view::PagePoint;
use slint::{Model, VecModel};

use crate::keys::ListKey;
use crate::list::{Extent, ListScroll};
use crate::outline::Outline;
use crate::rows;
use crate::scroll::Bar;
use crate::{MainWindow, OutlineRow};

/// Height of an outline row in logical pixels.
const ROW: f64 = 30.0;
/// Rows start at a multiple of this many pixels, so that positions stay exact
/// in the 32-bit floats of the GUI.
const ORIGIN_STEP: f64 = 65_536.0;

/// What the sidebar shows besides its own state.
pub struct Contents<'a> {
    pub outline: Option<&'a Outline>,
    /// The place in the document that decides about the current section.
    pub place: Option<PagePoint>,
}

/// State of the sidebar in the window.
pub struct Sidebar {
    open: bool,
    /// Size of the list in device pixels, and device pixels per logical pixel.
    width: f64,
    height: f64,
    scale: f64,
    scroll: ListScroll,
    /// Entry the keyboard is on.
    cursor: Option<u32>,
    /// Entry the user has gone to, until the document is scrolled.
    pinned: Option<u32>,
    section: Option<u32>,
    entries: Vec<u32>,
    row_model: Rc<VecModel<OutlineRow>>,
}

impl Sidebar {
    /// Creates the models and hands them to the window.
    pub fn new(ui: &MainWindow) -> Self {
        let out = Self {
            open: ui.get_sidebar_open(),
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            scroll: ListScroll::default(),
            cursor: None,
            pinned: None,
            section: None,
            entries: Vec::new(),
            row_model: Rc::default(),
        };
        ui.set_outline_rows(out.row_model.clone().into());
        out
    }

    /// Reads from the window whether the sidebar is open and how large it is.
    ///
    /// Returns `true` if anything has changed.
    pub fn read_window(&mut self, ui: &MainWindow) -> bool {
        let now = (
            ui.get_sidebar_open(),
            f64::from(ui.get_list_width()).round(),
            f64::from(ui.get_list_height()).round(),
            f64::from(ui.get_device_scale()),
        );
        if now == (self.open, self.width, self.height, self.scale) {
            return false;
        }
        if now.0 != self.open {
            // Finds the current section again.
            self.section = None;
        }
        (self.open, self.width, self.height, self.scale) = now;
        true
    }

    /// Forgets everything about the previous document.
    pub fn clear(&mut self) {
        self.scroll = ListScroll::default();
        self.cursor = None;
        self.pinned = None;
        self.section = None;
        self.entries.clear();
        self.row_model.clear();
    }

    /// Returns `true` while the outline is scrolling by itself.
    pub fn is_active(&self) -> bool {
        self.scroll.is_active()
    }

    /// Continues the scrolling.
    pub fn advance(&mut self, elapsed: Duration) {
        self.scroll.advance(elapsed);
    }

    /// Scrolls the outline by a distance in device pixels.
    pub fn scroll_by(&mut self, distance: f64, contents: &Contents, smooth: bool) {
        let extent = self.extent(contents);
        self.scroll.scroll_by(distance, extent, smooth);
    }

    /// Scrolls the outline as its scroll bar asks for, from 0 to 1.
    pub fn scroll_bar(&mut self, position: f32, contents: &Contents) {
        let extent = self.extent(contents);
        let offset = Bar::offset(position, extent.view, extent.content);
        self.scroll.scroll_to(offset, extent, false);
    }

    /// Makes an entry the current section until the document is scrolled.
    pub fn pin(&mut self, entry: Option<u32>) {
        self.pinned = entry;
        self.cursor = entry.or(self.cursor);
    }

    /// Opens or closes a branch of the outline.
    pub fn toggle(&mut self, entry: u32, outline: &mut Outline) {
        let open = outline.entry(entry).is_some_and(|e| e.expanded);
        outline.set_expanded(entry, !open);
        self.cursor = Some(entry);
    }

    /// Carries out a key press in the outline.
    ///
    /// Returns the entry to go to, if any.
    pub fn key(&mut self, key: ListKey, outline: &mut Outline) -> Option<u32> {
        let start = self.cursor.or(self.section).unwrap_or(0);
        // A closed branch may hide the entry; its parent stands in for it.
        let row = outline.row_of(start)?;
        let entry = outline.rows()[row];
        let is_open = outline.has_children(entry) && outline.entry(entry)?.expanded;
        let to_row = |row: usize| outline.rows().get(row).copied();
        let next = match key {
            _ if self.cursor.is_none() && key != ListKey::Activate => Some(entry),
            ListKey::Up => row.checked_sub(1).and_then(to_row),
            ListKey::Down => to_row(row + 1),
            ListKey::First => to_row(0),
            ListKey::Last => outline.rows().last().copied(),
            ListKey::Left if !is_open => outline.parent(entry),
            ListKey::Right if is_open => to_row(row + 1),
            ListKey::Left | ListKey::Right => {
                outline.set_expanded(entry, key == ListKey::Right);
                Some(entry)
            }
            ListKey::Activate => return Some(entry),
        };
        self.cursor = next.or(Some(entry));
        let row = self.cursor.and_then(|c| outline.row_of(c))?;
        self.reveal_row(row, outline);
        None
    }

    /// Brings the outline in line with the document.
    pub fn show(&mut self, ui: &MainWindow, contents: Contents) {
        if !self.open || self.width < 1.0 || self.height < 1.0 {
            return;
        }
        let extent = self.extent(&contents);
        self.scroll.fit(extent);
        if let Some(outline) = contents.outline {
            self.show_outline(ui, outline, contents.place);
        }

        let offset = self.scroll.offset();
        let bar = Bar::new(offset, extent.view, extent.content);
        ui.set_list_origin((origin(offset) - offset) as f32);
        ui.set_list_position(bar.position);
        ui.set_list_share(bar.size);
    }

    fn show_outline(&mut self, ui: &MainWindow, outline: &Outline, place: Option<PagePoint>) {
        let section = self
            .pinned
            .or_else(|| place.and_then(|p| outline.section_at(p.page, p.y as f32)));
        let height = self.row_height();
        let row = section.and_then(|s| outline.row_of(s));
        if section != self.section {
            self.section = section;
            if let Some(row) = row {
                self.reveal_row(row, outline);
            }
        }
        ui.set_outline_row_height(height as f32);
        ui.set_section(row.map_or(-1, |row| outline.rows()[row] as i32));

        let offset = self.scroll.offset();
        let rows = outline.rows();
        let first = ((offset / height) as usize).min(rows.len());
        let end = (((offset + self.height) / height).ceil() as usize).clamp(first, rows.len());
        let make = |row: usize| {
            let entry = rows[row];
            let e = outline.entry(entry);
            OutlineRow {
                entry: entry as i32,
                top: (row as f64 * height - origin(offset)) as f32,
                title: e.map_or("", |e| &e.title).into(),
                depth: e.map_or(0, |e| e.depth as i32),
                branch: outline.has_children(entry),
                expanded: e.is_some_and(|e| e.expanded),
                usable: e.is_some_and(|e| e.place.is_some()),
            }
        };
        rows::sync(
            &mut self.entries,
            &rows[first..end],
            |row| {
                self.row_model.remove(row);
            },
            |row, _| self.row_model.insert(row, make(first + row)),
        );
        for i in 0..end - first {
            update(&*self.row_model, i, make(first + i));
        }

        let cursor = self.cursor.or(section).and_then(|c| outline.row_of(c));
        ui.set_outline_cursor(cursor.map_or(-1, |row| rows[row] as i32));
        ui.set_outline_cursor_row(position_in(first..end, cursor));
    }

    fn row_height(&self) -> f64 {
        (ROW * self.scale).round()
    }

    fn reveal_row(&mut self, row: usize, outline: &Outline) {
        let height = self.row_height();
        let top = row as f64 * height;
        let extent = Extent {
            content: outline.rows().len() as f64 * height,
            view: self.height,
        };
        self.scroll.reveal(top, top + height, 2.0 * height, extent);
    }

    fn extent(&self, contents: &Contents) -> Extent {
        let rows = contents.outline.map_or(0, |o| o.rows().len());
        Extent {
            content: rows as f64 * self.row_height(),
            view: self.height,
        }
    }
}

/// Returns the position that rows in the window refer to.
fn origin(offset: f64) -> f64 {
    (offset / ORIGIN_STEP).floor() * ORIGIN_STEP
}

fn position_in(range: Range<usize>, row: Option<usize>) -> i32 {
    row.filter(|row| range.contains(row))
        .map_or(-1, |row| (row - range.start) as i32)
}

/// Sets a row only if it differs, because every set redraws it.
fn update<T: PartialEq + Clone + 'static>(model: &VecModel<T>, row: usize, value: T) {
    if model.row_data(row).as_ref() != Some(&value) {
        model.set_row_data(row, value);
    }
}
