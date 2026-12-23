//! Shows the matches of a search on the visible pages.

use std::rc::Rc;

use blatt_view::{PageSlot, Rect};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::rows::{self, Change};
use crate::search::{Hit, Search};
use crate::strips::{self, Scene, Strips};
use crate::ui::Theme;
use crate::{Area, MainWindow};

/// The highlights in the document view.
///
/// Most pages have an element for each of their highlights. The areas of these
/// are in points and never change, so scrolling and zooming only move the few
/// pages they belong to. Pages full of highlights get [`Strips`] instead, which
/// look the same.
pub struct Highlights {
    search: u64,
    strips: Strips,
    /// Pages whose highlights are elements.
    pages: Vec<u32>,
    places: Vec<Rect>,
    hits: Rc<VecModel<ModelRc<Area>>>,
    place_model: Rc<VecModel<Area>>,
    current: Option<Hit>,
    current_hits: Rc<VecModel<Area>>,
}

impl Highlights {
    /// Creates the models and hands them to the window.
    pub fn new(ui: &MainWindow) -> Self {
        let out = Self {
            search: 0,
            strips: Strips::new(),
            pages: Vec::new(),
            places: Vec::new(),
            hits: Rc::default(),
            place_model: Rc::default(),
            current: None,
            current_hits: Rc::default(),
        };
        ui.set_hit_strips(out.strips.images());
        ui.set_hit_strip_areas(out.strips.areas());
        ui.set_hits(out.hits.clone().into());
        ui.set_hit_pages(out.place_model.clone().into());
        ui.set_current_hits(out.current_hits.clone().into());
        out
    }

    /// Highlights the matches of `search` in `scene`.
    pub fn show(&mut self, ui: &MainWindow, search: Option<&Search>, scene: &Scene) {
        let id = search.map_or(0, |s| s.id);
        if id != self.search {
            self.search = id;
            self.strips.clear();
            self.pages.clear();
            self.places.clear();
            self.hits.clear();
            self.place_model.clear();
            self.current = None;
            self.current_hits.clear();
        }
        let Some(search) = search else { return };

        let matches = |page: u32| search.matches(page).filter(|m| m.len() > 0);
        let (painted, shown): (Vec<PageSlot>, Vec<PageSlot>) = scene
            .pages
            .iter()
            .filter(|p| matches(p.index).is_some())
            .partition(|p| {
                let marks = matches(p.index).map_or(0, |m| m.rects().len());
                strips::pays_off(p, marks)
            });
        let color = ui.global::<Theme>().get_hit();
        self.strips.show(scene, &painted, search, color);

        let keys: Vec<u32> = shown.iter().map(|p| p.index).collect();
        let place = |p: &PageSlot| Rect {
            x: p.rect.x - scene.origin.x,
            y: p.rect.y - scene.origin.y,
            ..p.rect
        };
        rows::sync(&mut self.pages, &keys, |change| match change {
            Change::Remove(row) => {
                self.places.remove(row);
                self.hits.remove(row);
                self.place_model.remove(row);
            }
            Change::Insert(row, page) => {
                let at = place(&shown[row]);
                self.places.insert(row, at);
                // The place first: an element reads it as soon as its matches exist.
                self.place_model.insert(row, at.into());
                let areas = matches(page).map_or(&[][..], |m| m.rects());
                let areas: Vec<Area> = areas.iter().map(|&r| r.into()).collect();
                self.hits.insert(row, Rc::new(VecModel::from(areas)).into());
            }
        });
        for (row, page) in shown.iter().enumerate() {
            let at = place(page);
            if self.places[row] != at {
                self.places[row] = at;
                slint::Model::set_row_data(&*self.place_model, row, at.into());
            }
        }

        let current = search.current();
        let page = current.and_then(|hit| scene.pages.iter().find(|p| p.index == hit.page));
        if let Some(page) = page {
            ui.set_current_hit_page(place(page).into());
        }
        let current = current.filter(|_| page.is_some());
        let row = current.and_then(|hit| self.pages.binary_search(&hit.page).ok());
        ui.set_current_hit_row(row.map_or(-1, |row| row as i32));
        if current != self.current {
            self.current = current;
            let range = current.and_then(|hit| Some(matches(hit.page)?.match_range(hit.index)));
            let range = range.unwrap_or_default();
            ui.set_current_hit_first(range.start as i32);
            ui.set_current_hit_end(range.end as i32);
            let areas = current.map_or(&[][..], |_| search.current_rects());
            self.current_hits
                .set_vec(areas.iter().map(|&r| r.into()).collect::<Vec<Area>>());
        }
    }

    /// Returns whether strips and whether elements are shown.
    #[cfg(feature = "pixel-check")]
    pub fn forms(&self) -> [bool; 2] {
        [!self.strips.is_empty(), !self.pages.is_empty()]
    }
}

impl From<blatt_text::Rect> for Area {
    fn from(r: blatt_text::Rect) -> Self {
        Self {
            x: r.x0,
            y: r.y0,
            width: r.width(),
            height: r.height(),
        }
    }
}
