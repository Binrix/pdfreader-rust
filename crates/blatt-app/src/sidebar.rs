//! Shows outline, thumbnails and matches in the sidebar.
//!
//! Only the rows in view exist in the window, so that documents with
//! thousands of pages or headings cost no more than short ones.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use blatt_view::{Job, PagePoint, Rect};
use slint::{Image, Model, VecModel};

use crate::keys::ListKey;
use crate::labels::Labels;
use crate::list::{Extent, ListScroll};
use crate::match_list::{MatchList, View};
use crate::outline::Outline;
use crate::page_map::Moves;
use crate::page_set::PageSet;
use crate::rows::{self, Change};
use crate::scroll::Bar;
use crate::search::Search;
use crate::thumbs::Thumbs;
use crate::{Area, MainWindow, OutlineRow, SidebarTab, ThumbCell};

/// Height of an outline row in logical pixels.
const ROW: f64 = 30.0;
/// Rows start at a multiple of this many pixels, so that positions stay exact
/// in the 32-bit floats of the GUI.
const ORIGIN_STEP: f64 = 65_536.0;

/// Where the user wants to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    Page(u32),
    Entry(u32),
}

/// What the lists show besides their own state.
pub struct Contents<'a> {
    pub outline: Option<&'a Outline>,
    pub thumbs: &'a mut Thumbs,
    pub labels: &'a Labels,
    pub search: Option<&'a Search>,
    /// The pages that the user has selected in the thumbnails.
    pub selected: &'a PageSet,
    /// The pages that are being moved with the mouse, which are the selected ones.
    pub dragged: Option<Dragged>,
    /// The current page.
    pub page: u32,
    /// The place on the current page that decides about the current section.
    pub place: Option<PagePoint>,
}

/// Pages that are being moved with the mouse.
#[derive(Debug, Clone, Copy)]
pub struct Dragged {
    /// The line in the list that shows where they go, or `None` if they stay where they are.
    pub mark: Option<Rect>,
}

/// State of the sidebar in the window.
pub struct Sidebar {
    open: bool,
    tab: SidebarTab,
    /// Size of the list in device pixels, and device pixels per logical pixel.
    width: f64,
    height: f64,
    scale: f64,
    outline_scroll: ListScroll,
    thumb_scroll: ListScroll,
    pub matches: MatchList,
    /// Entry the keyboard is on.
    cursor: Option<u32>,
    /// Entry the user has gone to, until the document is scrolled.
    pinned: Option<u32>,
    section: Option<u32>,
    page: Option<u32>,
    entries: Vec<u32>,
    row_model: Rc<VecModel<OutlineRow>>,
    pages: Vec<u32>,
    /// The picture that each of the thumbnails has, by the id of its tile.
    pictured: Vec<Option<u64>>,
    cell_model: Rc<VecModel<ThumbCell>>,
    image_model: Rc<VecModel<Image>>,
}

impl Sidebar {
    /// Creates the models and hands them to the window.
    pub fn new(ui: &MainWindow) -> Self {
        let out = Self {
            open: ui.get_sidebar_open(),
            tab: ui.get_sidebar_tab(),
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            outline_scroll: ListScroll::default(),
            thumb_scroll: ListScroll::default(),
            matches: MatchList::new(ui),
            cursor: None,
            pinned: None,
            section: None,
            page: None,
            entries: Vec::new(),
            row_model: Rc::default(),
            pages: Vec::new(),
            pictured: Vec::new(),
            cell_model: Rc::default(),
            image_model: Rc::default(),
        };
        ui.set_outline_rows(out.row_model.clone().into());
        ui.set_thumb_cells(out.cell_model.clone().into());
        ui.set_thumb_images(out.image_model.clone().into());
        out
    }

    /// Reads from the window whether the sidebar is open and how large it is.
    ///
    /// Returns `true` if anything has changed.
    pub fn read_window(&mut self, ui: &MainWindow) -> bool {
        let now = (
            ui.get_sidebar_open(),
            ui.get_sidebar_tab(),
            f64::from(ui.get_list_width()).round(),
            f64::from(ui.get_list_height()).round(),
            f64::from(ui.get_device_scale()),
        );
        if now == (self.open, self.tab, self.width, self.height, self.scale) {
            return false;
        }
        if (now.0, now.1) != (self.open, self.tab) {
            // Finds the current section or page again.
            self.section = None;
            self.page = None;
        }
        if now.4 != self.scale {
            // The pictures belong to another monitor.
            self.pictured.fill(None);
        }
        (self.open, self.tab, self.width, self.height, self.scale) = now;
        true
    }

    /// Forgets everything about the previous document.
    pub fn clear(&mut self) {
        self.matches.clear();
        self.outline_scroll = ListScroll::default();
        self.thumb_scroll = ListScroll::default();
        self.cursor = None;
        self.pinned = None;
        self.section = None;
        self.page = None;
        self.entries.clear();
        self.row_model.clear();
        self.pages.clear();
        self.pictured.clear();
        self.cell_model.clear();
        self.image_model.clear();
    }

    /// Returns `true` while a list is scrolling by itself.
    pub fn is_active(&self) -> bool {
        let matches = &self.matches.scroll;
        self.outline_scroll.is_active() || self.thumb_scroll.is_active() || matches.is_active()
    }

    /// Continues the scrolling.
    pub fn advance(&mut self, elapsed: Duration) {
        self.outline_scroll.advance(elapsed);
        self.thumb_scroll.advance(elapsed);
        self.matches.scroll.advance(elapsed);
    }

    /// Returns whether the sidebar is open, and what it shows then.
    pub fn state(&self) -> (bool, SidebarTab) {
        (self.open, self.tab)
    }

    /// Returns whether the list of matches is in the window.
    pub fn shows_matches(&self) -> bool {
        self.open && self.tab == SidebarTab::Matches
    }

    /// Returns the size of the lists.
    pub fn view(&self) -> View {
        View {
            width: self.width,
            height: self.height,
            scale: self.scale,
        }
    }

    /// Scrolls the visible list by a distance in device pixels.
    pub fn scroll_by(&mut self, distance: f64, contents: &Contents, smooth: bool) {
        self.matches.catch_up(contents.search, self.view());
        let extent = self.extent(contents);
        self.scroll().scroll_by(distance, extent, smooth);
    }

    /// Scrolls the visible list as its scroll bar asks for, from 0 to 1.
    pub fn scroll_bar(&mut self, position: f32, contents: &Contents) {
        self.matches.catch_up(contents.search, self.view());
        let extent = self.extent(contents);
        let offset = Bar::offset(position, extent.view, extent.content);
        self.scroll().scroll_to(offset, extent, false);
    }

    /// Makes an entry the current section until the document is scrolled.
    pub fn pin(&mut self, entry: Option<u32>) {
        self.pinned = entry;
        self.cursor = entry.or(self.cursor);
    }

    /// Goes along with the pages to where an edit has moved them, and with it `search` already.
    pub fn rearrange(&mut self, moves: &Moves, search: Option<&Search>) {
        // As long as it is the same page, the list does not go there only because of its number.
        self.page = self.page.and_then(|page| moves.to(page));
        self.matches.rearrange(moves, search, self.view());
    }

    /// Scrolls the thumbnails just far enough to show a page.
    pub fn reveal_page(&mut self, page: u32, thumbs: &Thumbs) {
        let extent = Extent {
            content: thumbs.height(),
            view: self.height,
        };
        if let Some(cell) = thumbs.cell(page) {
            let margin = (self.height * 0.1).round();
            self.thumb_scroll
                .reveal(cell.area.y, cell.area.bottom(), margin, extent);
        }
    }

    /// Follows the thumbnails, whose rows have moved by `distance` because pages have changed.
    pub fn follow_thumbs(&mut self, distance: f64) {
        self.thumb_scroll.shift(distance);
    }

    /// Returns how far the thumbnails are scrolled, in device pixels.
    pub fn thumb_offset(&self) -> f64 {
        self.thumb_scroll.offset()
    }

    /// Opens or closes a branch of the outline.
    pub fn toggle(&mut self, entry: u32, outline: &mut Outline) {
        let open = outline.entry(entry).is_some_and(|e| e.expanded);
        outline.set_expanded(entry, !open);
        self.cursor = Some(entry);
    }

    /// Returns whether the visible list has a use for a key.
    ///
    /// Where the rows follow the document, the keys for a page are better off there.
    pub fn takes(&self, key: ListKey) -> bool {
        self.shows_matches() || !matches!(key, ListKey::PageUp | ListKey::PageDown)
    }

    /// Carries out a key press in the outline or the thumbnails.
    ///
    /// Returns where to go in the document, if anywhere.
    pub fn key(
        &mut self,
        key: ListKey,
        outline: Option<&mut Outline>,
        thumbs: &Thumbs,
        page: u32,
        page_count: u32,
    ) -> Option<Goal> {
        if self.tab == SidebarTab::Thumbnails {
            let last = page_count.checked_sub(1)?;
            let page = match key {
                ListKey::Up => page.checked_sub(thumbs.columns())?,
                ListKey::Down => page + thumbs.columns(),
                ListKey::Left => page.checked_sub(1)?,
                ListKey::Right => page + 1,
                ListKey::First => 0,
                ListKey::Last => last,
                ListKey::Activate => page,
                ListKey::PageUp | ListKey::PageDown | ListKey::All => return None,
            };
            return (page <= last).then_some(Goal::Page(page));
        }

        let outline = outline?;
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
            ListKey::PageUp | ListKey::PageDown | ListKey::All => return None,
            ListKey::Activate => return Some(Goal::Entry(entry)),
        };
        self.cursor = next.or(Some(entry));
        let row = self.cursor.and_then(|c| outline.row_of(c))?;
        self.reveal_row(row, outline);
        None
    }

    /// Brings the visible list in line with the document.
    ///
    /// Returns the thumbnails to render, most urgent first.
    pub fn show(&mut self, ui: &MainWindow, mut contents: Contents) -> Vec<Job> {
        if !self.open || self.width < 1.0 || self.height < 1.0 {
            contents.thumbs.cancel_all();
            return Vec::new();
        }
        contents.thumbs.set_view(self.width, self.scale);
        if self.tab == SidebarTab::Matches {
            contents.thumbs.cancel_all();
            let view = self.view();
            self.matches
                .show(ui, contents.search, contents.labels, view);
        }
        let extent = self.extent(&contents);
        self.scroll().fit(extent);
        match self.tab {
            SidebarTab::Outline => {
                contents.thumbs.cancel_all();
                if let Some(outline) = contents.outline {
                    self.show_outline(ui, outline, contents.place);
                }
            }
            SidebarTab::Thumbnails => self.show_thumbs(ui, &mut contents),
            SidebarTab::Matches => {}
        }

        let offset = self.scroll().offset();
        let bar = Bar::new(offset, extent.view, extent.content);
        ui.set_list_origin((origin(offset) - offset) as f32);
        ui.set_list_position(bar.position);
        ui.set_list_share(bar.size);
        if self.tab == SidebarTab::Thumbnails {
            contents.thumbs.plan(offset, offset + self.height)
        } else {
            Vec::new()
        }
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

        let offset = self.outline_scroll.offset();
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
            |change| match change {
                Change::Remove(row) => {
                    self.row_model.remove(row);
                }
                Change::Insert(row, _) => self.row_model.insert(row, make(first + row)),
            },
        );
        for i in 0..end - first {
            rows::update(&*self.row_model, i, make(first + i));
        }

        let cursor = self.cursor.or(section).and_then(|c| outline.row_of(c));
        ui.set_outline_cursor(cursor.map_or(-1, |row| rows[row] as i32));
        ui.set_outline_cursor_row(position_in(first..end, cursor));
    }

    fn show_thumbs(&mut self, ui: &MainWindow, contents: &mut Contents) {
        let thumbs = &mut *contents.thumbs;
        if self.page != Some(contents.page) {
            self.page = Some(contents.page);
            self.reveal_page(contents.page, thumbs);
        }
        let offset = self.thumb_scroll.offset();
        let origin = origin(offset);
        let pages = thumbs.pages_in(offset, offset + self.height);
        let keys: Vec<u32> = pages.clone().collect();
        let area = |r: Rect| {
            Area::from(Rect {
                y: r.y - origin,
                ..r
            })
        };
        let make = |page: u32| {
            let cell = thumbs.cell(page);
            ThumbCell {
                page: page as i32,
                label: contents.labels.of(page).into(),
                cell: cell.map(|c| area(c.area)).unwrap_or_default(),
                image: cell.map(|c| area(c.image)).unwrap_or_default(),
                selected: contents.selected.contains(page),
                dragged: contents.dragged.is_some() && contents.selected.contains(page),
            }
        };
        rows::sync(&mut self.pages, &keys, |change| match change {
            Change::Remove(row) => {
                self.pictured.remove(row);
                self.image_model.remove(row);
                self.cell_model.remove(row);
            }
            Change::Insert(row, page) => {
                let picture = thumbs.picture(page);
                self.pictured.insert(row, picture.map(|p| p.id));
                // The cell first: an element reads it as soon as its image exists.
                self.cell_model.insert(row, make(page));
                self.image_model
                    .insert(row, picture.map(|p| p.pixels.image()).unwrap_or_default());
            }
        });
        for (row, &page) in keys.iter().enumerate() {
            rows::update(&*self.cell_model, row, make(page));
            let picture = thumbs.picture(page);
            let id = picture.map(|picture| picture.id);
            // Without a picture, the one that is there belongs to a page that was here before,
            // unless it is from another monitor.
            if self.pictured[row] != id {
                self.pictured[row] = id;
                let image = picture.map(|picture| picture.pixels.image());
                self.image_model
                    .set_row_data(row, image.unwrap_or_default());
            }
        }
        ui.set_dragging_pages(contents.dragged.is_some());
        let mark = contents.dragged.and_then(|dragged| dragged.mark);
        ui.set_shows_drop_mark(mark.is_some());
        ui.set_drop_mark(mark.map(area).unwrap_or_default());
        let current = pages.contains(&contents.page).then_some(contents.page);
        ui.set_page_cell(current.map_or(-1, |page| (page - pages.start) as i32));
    }

    /// Returns the pages in the window that show their picture.
    #[cfg(feature = "pixel-check")]
    pub fn pictured_pages(&self) -> impl Iterator<Item = u32> + '_ {
        let visible = self.open && self.tab == SidebarTab::Thumbnails;
        self.pages
            .iter()
            .zip(&self.pictured)
            .filter(move |(_, pictured)| visible && pictured.is_some())
            .map(|(&page, _)| page)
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
        self.outline_scroll
            .reveal(top, top + height, 2.0 * height, extent);
    }

    fn scroll(&mut self) -> &mut ListScroll {
        match self.tab {
            SidebarTab::Outline => &mut self.outline_scroll,
            SidebarTab::Thumbnails => &mut self.thumb_scroll,
            SidebarTab::Matches => &mut self.matches.scroll,
        }
    }

    fn extent(&self, contents: &Contents) -> Extent {
        Extent {
            content: match self.tab {
                SidebarTab::Outline => {
                    let rows = contents.outline.map_or(0, |o| o.rows().len());
                    rows as f64 * self.row_height()
                }
                SidebarTab::Thumbnails => contents.thumbs.height(),
                SidebarTab::Matches => return MatchList::extent(contents.search, self.view()),
            },
            view: self.height,
        }
    }
}

/// Returns the position that rows in the window refer to.
pub fn origin(offset: f64) -> f64 {
    (offset / ORIGIN_STEP).floor() * ORIGIN_STEP
}

/// Returns which of the rows in `range` this is, or -1.
pub fn position_in(range: Range<usize>, row: Option<usize>) -> i32 {
    row.filter(|row| range.contains(row))
        .map_or(-1, |row| (row - range.start) as i32)
}
