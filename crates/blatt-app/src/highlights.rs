//! Shows the matches of a search and the selected text on the visible pages.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use blatt_view::{PageSlot, Rect};
use slint::{Color, ComponentHandle, ModelRc, VecModel};

use crate::rows::{self, Change};
use crate::search::{Hit, Search};
use crate::selection::MarkedPages;
use crate::strips::{self, Marks, Scene, Strips};
use crate::turns::Turn;
use crate::ui::Theme;
use crate::{Area, MainWindow, MarkSet};

/// Highlights of one color.
///
/// Most pages have an element for each of their highlights. The areas of these
/// are relative to the page and rarely change, so scrolling and zooming only move
/// the few pages they belong to. Pages full of highlights get [`Strips`] instead, which
/// look the same.
struct Layer {
    strips: Strips,
    /// Pages whose highlights are elements, and the version of the highlights shown.
    pages: Vec<u32>,
    versions: Vec<u64>,
    areas: Vec<Rc<VecModel<Area>>>,
    area_model: Rc<VecModel<ModelRc<Area>>>,
    places: Rc<VecModel<Area>>,
}

impl Layer {
    fn new() -> Self {
        Self {
            strips: Strips::new(),
            pages: Vec::new(),
            versions: Vec::new(),
            areas: Vec::new(),
            area_model: Rc::default(),
            places: Rc::default(),
        }
    }

    /// Returns the models for the window.
    fn set(&self) -> MarkSet {
        MarkSet {
            strips: self.strips.images(),
            strip_areas: self.strips.areas(),
            marks: self.area_model.clone().into(),
            pages: self.places.clone().into(),
        }
    }

    fn clear(&mut self) {
        self.strips.clear();
        self.pages.clear();
        self.versions.clear();
        self.areas.clear();
        self.area_model.clear();
        self.places.clear();
    }

    /// Highlights `marks` in `scene`.
    fn show<M: Marks>(&mut self, scene: &Scene, marks: &M, color: Color) {
        let (painted, shown): (Vec<PageSlot>, Vec<PageSlot>) = scene
            .pages
            .iter()
            .filter(|p| !marks.areas(p.index).is_empty())
            .partition(|p| strips::pays_off::<M>(p, marks.areas(p.index).len()));
        self.strips.show(scene, &painted, marks, color);

        let areas = |page: &PageSlot| -> Vec<Area> {
            let (areas, turn) = (marks.areas(page.index).iter(), scene.turn(page));
            areas.map(|r| strips::share(r, page, turn)).collect()
        };
        let keys: Vec<u32> = shown.iter().map(|p| p.index).collect();
        rows::sync(&mut self.pages, &keys, |change| match change {
            Change::Remove(row) => {
                self.versions.remove(row);
                self.areas.remove(row);
                self.area_model.remove(row);
                self.places.remove(row);
            }
            Change::Insert(row, page) => {
                // The place first: an element reads it as soon as its highlights exist.
                self.places.insert(row, place(&shown[row], scene));
                self.versions.insert(row, marks.version(page));
                let model = Rc::new(VecModel::from(areas(&shown[row])));
                self.areas.insert(row, Rc::clone(&model));
                self.area_model.insert(row, model.into());
            }
        });
        for (row, page) in shown.iter().enumerate() {
            rows::update(&self.places, row, place(page, scene));
            let version = marks.version(page.index);
            if std::mem::replace(&mut self.versions[row], version) != version {
                rows::replace(&self.areas[row], &areas(page));
            }
        }
    }

    /// Returns whether strips and whether elements are shown.
    #[cfg(feature = "pixel-check")]
    fn forms(&self) -> [bool; 2] {
        [!self.strips.is_empty(), !self.pages.is_empty()]
    }
}

/// Returns where a page is in the window, relative to the origin of all positions.
fn place(page: &PageSlot, scene: &Scene) -> Area {
    Area::from(Rect {
        x: page.rect.x - scene.origin.x,
        y: page.rect.y - scene.origin.y,
        ..page.rect
    })
}

/// The highlights in the document view.
pub struct Highlights {
    search: u64,
    hits: Layer,
    current: Option<Hit>,
    current_hits: Rc<VecModel<Area>>,
    selected: Layer,
}

impl Highlights {
    /// Creates the models and hands them to the window.
    pub fn new(ui: &MainWindow) -> Self {
        let out = Self {
            search: 0,
            hits: Layer::new(),
            current: None,
            current_hits: Rc::default(),
            selected: Layer::new(),
        };
        ui.set_hits(out.hits.set());
        ui.set_current_hits(out.current_hits.clone().into());
        ui.set_selected(out.selected.set());
        out
    }

    /// Forgets where highlights are, because pages have been turned, moved or deleted.
    pub fn forget_positions(&mut self) {
        self.hits.clear();
        self.selected.clear();
        self.current = None;
        // There can be no other one that would take its place.
        self.current_hits.clear();
    }

    /// Highlights the selected text in `scene`.
    pub fn show_selection(&mut self, ui: &MainWindow, marked: &MarkedPages, scene: &Scene) {
        let color = ui.global::<Theme>().get_selection();
        self.selected.show(scene, marked, color);
    }

    /// Highlights the matches of `search` in `scene`.
    pub fn show_search(&mut self, ui: &MainWindow, search: Option<&Search>, scene: &Scene) {
        let id = search.map_or(0, |s| s.id);
        if id != self.search {
            self.search = id;
            self.hits.clear();
            self.current = None;
            self.current_hits.clear();
        }
        let Some(search) = search else { return };
        self.hits
            .show(scene, search, ui.global::<Theme>().get_hit());

        let current = search.current();
        let page = current.and_then(|hit| scene.pages.iter().find(|p| p.index == hit.page));
        if let Some(page) = page {
            ui.set_current_hit_page(place(page, scene));
        }
        let current = current.filter(|_| page.is_some());
        let row = current.and_then(|hit| self.hits.pages.binary_search(&hit.page).ok());
        ui.set_current_hit_row(row.map_or(-1, |row| row as i32));
        if current != self.current {
            self.current = current;
            let range = current.map_or(0..0, |hit| search.left_out(hit.page));
            ui.set_current_hit_first(range.start as i32);
            ui.set_current_hit_end(range.end as i32);
            let areas = page.map(|page| {
                let (areas, turn) = (search.current_rects().iter(), scene.turn(page));
                areas
                    .map(|r| strips::share(r, page, turn))
                    .collect::<Vec<_>>()
            });
            self.current_hits.set_vec(areas.unwrap_or_default());
        }
    }

    /// Returns whether strips and whether elements are shown, for matches and for selected text.
    #[cfg(feature = "pixel-check")]
    pub fn forms(&self) -> [[bool; 2]; 2] {
        [self.hits.forms(), self.selected.forms()]
    }
}

impl Marks for Search {
    const PIXELS_PER_MARK: f64 = 4096.0;

    fn areas(&self, page: u32) -> &[blatt_text::Rect] {
        self.matches(page).map_or(&[], |m| m.rects())
    }

    fn version(&self, _: u32) -> u64 {
        // The matches on a page arrive all at once and stay the same.
        0
    }

    fn left_out(&self, page: u32) -> Range<usize> {
        let current = self.current().filter(|hit| hit.page == page);
        let range = current.and_then(|hit| Some(self.matches(page)?.match_range(hit.index)));
        range.unwrap_or_default()
    }

    fn strip_version(&self, page: &PageSlot, turn: Turn, strip: Rect) -> u64 {
        let current = self.current().filter(|hit| hit.page == page.index);
        let mut areas = self.current_rects().iter();
        current
            .filter(|_| areas.any(|r| strips::on_pixels(r, page, turn).intersects(&strip)))
            .map_or(0, |hit| hit.index as u64 + 1)
    }
}

impl Marks for MarkedPages {
    // A line of text covers far more of the page than a match, and elements that large take
    // longer to draw. Painting is faster from about 20 lines on a page at 100 % on.
    const PIXELS_PER_MARK: f64 = 65_536.0;

    fn areas(&self, page: u32) -> &[blatt_text::Rect] {
        self.areas(page)
    }

    fn version(&self, page: u32) -> u64 {
        self.version(page)
    }

    fn left_out(&self, _: u32) -> Range<usize> {
        0..0
    }

    fn strip_version(&self, page: &PageSlot, turn: Turn, strip: Rect) -> u64 {
        // While the mouse drags, only the strip under it changes, so the areas count
        // and not the version of the page.
        let mut hasher = DefaultHasher::new();
        for r in self.areas(page.index) {
            let r = turn.area_shown(r);
            let (top, bottom) = (f64::from(r.y0), f64::from(r.y1));
            // A pixel more than enough, because the edges are rounded.
            if bottom * page.scale_y + 1.0 >= strip.y && top * page.scale_y - 1.0 <= strip.bottom()
            {
                [r.x0, r.y0, r.x1, r.y1].map(f32::to_bits).hash(&mut hasher);
            }
        }
        hasher.finish()
    }
}
