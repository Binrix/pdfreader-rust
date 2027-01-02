//! Selecting text with mouse and keyboard, and copying it.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use blatt_text::SelectableText;
use blatt_view::{Layout, PagePoint, PageSlot, Point, Rect};
use slint::{Timer, TimerMode};

use super::fill::Click;
use super::{App, with_app};
#[cfg(feature = "bench")]
use crate::copy::{self, Copier};
use crate::copy::{Copied, CopyError};
use crate::edge_scroll::EdgeScroll;
use crate::links::PageLinks;
use crate::selection::{CLICK_DISTANCE, Span};

/// How long the view has to rest before the text in it is read ahead, so that pages
/// that only pass by are not read.
const REST: Duration = Duration::from_millis(100);
/// How long copying may take before the user is told about it.
const PATIENCE: Duration = Duration::from_millis(300);
/// How long a notice stays, enough to read a sentence.
const NOTICE: Duration = Duration::from_secs(5);

/// The mouse while its button is held.
#[derive(Debug, Clone, Copy)]
pub struct Mouse {
    /// Position in logical pixels of the view; can be outside of it.
    at: (f32, f32),
    /// Where the button went down, in the same way.
    start: (f32, f32),
    /// The place in the opened file that is there, if that can become a click that follows a link.
    click: Option<PagePoint>,
    /// Whether it still is where it went down on a link.
    rests_on_link: bool,
    edge: EdgeScroll,
}

impl Mouse {
    /// Returns the place in the document under the mouse, or at the edge of the
    /// view that is closest to it.
    pub fn point(&self, layout: &Layout, viewport: Rect, scale: f32) -> Option<PagePoint> {
        let at = |position: f32, size: f64| f64::from(position * scale).clamp(0.0, size.max(0.0));
        layout.to_page(Point::new(
            viewport.x + at(self.at.0, viewport.width),
            viewport.y + at(self.at.1, viewport.height),
        ))
    }
}

/// A copy that has not been reported as done.
#[derive(Debug)]
pub struct Copying {
    id: u64,
    /// The passage; `None` for anything else.
    span: Option<Span>,
    pages: u32,
    /// Whether the user has been told, and with that how to stop it.
    is_announced: bool,
}

/// Counts pages for the user.
pub fn in_pages(count: u32) -> String {
    match count {
        1 => "1 page".into(),
        _ => format!("{count} pages"),
    }
}

/// Returns the numbers of `pages`, which follow each other.
pub fn range(pages: &[PageSlot]) -> Range<u32> {
    match pages {
        [first, .., last] => first.index..last.index + 1,
        [page] => page.index..page.index + 1,
        [] => 0..0,
    }
}

impl App {
    /// Begins to select at a position of the view in logical pixels, or extends the selection to it
    /// with Shift. A field of a form takes the press for itself.
    pub fn press(&mut self, at: (f32, f32), extend: bool, ctrl: bool) {
        let now = Instant::now();
        let is_repeated = self.selector.is_repeated(at, now);
        if let Some(place) = self.page_point(at).filter(|place| self.is_on_field(*place)) {
            self.finish_note();
            self.links.forget_click();
            self.selector.press(at, now, place, extend);
            self.press_on_field(Click {
                place,
                count: self.selector.clicks(),
                shift: extend,
                ctrl,
            });
            self.selector.clear();
            return self.selection_moved();
        }
        self.finish_writing();
        // Can move the view, so this comes before everything else.
        self.settle_click(is_repeated);
        self.forget_marked_word(is_repeated);
        self.marking.goes_on();
        let Some(point) = self.page_point(at) else {
            return;
        };
        self.selector.press(at, now, point, extend);
        if !extend && self.press_note(at, point, is_repeated) {
            // The mouse is busy with the note, and selects no text.
            self.selector.clear();
            return self.selection_moved();
        }
        self.mouse = Some(Mouse {
            at,
            start: at,
            click: (!is_repeated && !extend).then_some(point),
            rests_on_link: self.link_at(at).is_some(),
            edge: EdgeScroll::new(at),
        });
        self.selection_moved();
    }

    /// Selects up to a position of the view in logical pixels.
    ///
    /// A mouse can report its position eight times per frame, so this only notes it.
    pub fn drag(&mut self, at: (f32, f32)) {
        if self.drag_in_field(at) || self.drag_note(at) {
            return;
        }
        if let Some(mouse) = &mut self.mouse {
            // A hand that trembles while it clicks does not mean to select a character.
            if mouse.rests_on_link && (mouse.at.0 - at.0).hypot(mouse.at.1 - at.1) <= CLICK_DISTANCE
            {
                return;
            }
            mouse.rests_on_link = false;
            mouse.at = at;
            self.animate();
            self.selection_moved();
        }
    }

    /// Ends selecting; what is selected stays, or is marked if there is a tool for that in hand. If
    /// that is nothing, it was a click.
    pub fn release(&mut self) {
        if self.release_field() || self.release_note() {
            return;
        }
        let mouse = self.mouse;
        self.cancel_press();
        let has_moved = mouse.is_some_and(|mouse| {
            let (at, start) = (mouse.at, mouse.start);
            (at.0 - start.0).hypot(at.1 - start.1) > CLICK_DISTANCE
        });
        if mouse.is_some() && self.use_tool(has_moved) {
            return;
        }
        if let Some(Mouse {
            click: Some(pressed),
            at,
            ..
        }) = mouse
        {
            self.clicked(pressed, at);
        }
    }

    /// Ends selecting because something else has taken the mouse.
    pub(super) fn cancel_press(&mut self) {
        // The position that was reported last has not been looked at yet.
        self.show();
        self.mouse = None;
        self.marking.dragged = None;
        self.selector.release();
        self.animate();
        self.selection_moved();
    }

    pub(super) fn select_all(&mut self) {
        if let Some(document) = &self.document {
            let pages = document.viewer.layout().pages().len();
            self.mouse = None;
            self.selector.select_all(pages);
            self.selection_moved();
        }
    }

    /// Returns whether there is text at a position of the view in logical pixels.
    pub(super) fn has_text_at(&self, at: (f32, f32)) -> bool {
        let (Some(document), Some(p)) = (&self.document, self.page_point(at)) else {
            return false;
        };
        let text = document.page_texts.get(p.page);
        text.is_some_and(|text| {
            text.has_text_at(blatt_text::Point {
                x: p.x as f32,
                y: p.y as f32,
            })
        })
    }

    /// Leaves the innermost of what is going on: a long copy or marking, moving pages with the
    /// mouse, the selection of text or markings, the tool in hand, or the selection of pages.
    ///
    /// Returns `false` if there is neither. With the keyboard `in_search`, its field or its list,
    /// the search is what the user wants to leave, and the selection stays.
    pub(super) fn leave(&mut self, in_search: bool) -> bool {
        if self.copying.as_ref().is_some_and(|c| c.is_announced) {
            self.stop_copying();
            self.notify("Copying was cancelled");
            return true;
        }
        if self.stop_marking() {
            self.notify("Marking was cancelled");
            return true;
        }
        if self.cancel_drag() {
            return true;
        }
        if in_search {
            return false;
        }
        if self.marking.writing.is_some() {
            self.finish_writing();
            return true;
        }
        if self.discard_field() {
            return true;
        }
        if self.selector.span().is_none() {
            return self.leave_marks() || self.leave_tool() || self.deselect_pages();
        }
        self.mouse = None;
        self.selector.clear();
        self.selection_moved();
        true
    }

    /// Forgets everything about the selection, because another document comes.
    pub(super) fn forget_selection(&mut self) {
        self.selector = Default::default();
        self.marked = Default::default();
        self.mouse = None;
        self.reads_ahead = false;
        self.wanted_texts.clear();
        if self.copying.is_some() {
            self.stop_copying();
            self.notify("Copying was cancelled because another document was opened");
        }
    }

    /// Brings the window in line with the selection, with the next frame if there is one.
    fn selection_moved(&mut self) {
        self.selection_changed = true;
        if self.frames_announced {
            self.redraw();
        } else {
            self.show();
        }
    }

    /// Copies to nowhere from now on.
    #[cfg(feature = "bench")]
    pub fn spare_clipboard(&mut self) {
        self.copier = Copier::new(copy::no_clipboard());
    }

    /// Returns the logical pixel of the view at `shares` of its size.
    #[cfg(feature = "bench")]
    pub fn in_view(&self, shares: (f32, f32)) -> (f32, f32) {
        let pixels = |size: f64, share: f32| size as f32 / self.view.scale * share;
        (
            pixels(self.view.width, shares.0),
            pixels(self.view.height, shares.1),
        )
    }

    pub(super) fn scrolls_at_edge(&self) -> bool {
        self.edge_speed() != (0.0, 0.0)
    }

    pub(super) fn edge_speed(&self) -> (f32, f32) {
        let logical = |size: f64| size as f32 / self.view.scale;
        self.mouse.map_or((0.0, 0.0), |mouse| {
            let size = (logical(self.view.width), logical(self.view.height));
            mouse.edge.speed(mouse.at, size)
        })
    }

    /// Returns how far to scroll because the mouse drags past an edge of the view.
    pub(super) fn edge_step(&mut self, elapsed: Duration) -> Option<(f64, f64)> {
        let speed = self.edge_speed();
        let scale = self.view.scale;
        let step = self.mouse.as_mut()?.edge.advance(speed, scale, elapsed);
        (step != (0.0, 0.0)).then_some(step)
    }

    /// Asks for the text of the pages that need it.
    ///
    /// These are the pages in view, once it is sharp and rests. If they are part of the
    /// selection, they are needed at once, and the next ones too, so that highlights do not
    /// lag behind.
    pub(super) fn want_texts(&mut self, visible: Range<u32>, is_sharp: bool) {
        let Some(document) = &self.document else {
            return;
        };
        let view = document.viewer.viewport();
        if view != self.last_view {
            self.last_view = view;
            self.is_resting = false;
            self.rest.start(TimerMode::SingleShot, REST, || {
                with_app(|app| {
                    app.is_resting = true;
                    app.show();
                });
            });
        }
        let span = self.selector.span();
        let is_selected = |page| span.is_some_and(|s| s.on_page(page).is_some());
        let is_needed = self.selector.is_held() || visible.clone().any(is_selected);
        let mut pages: Vec<u32> = self.selector.awaited().collect();
        if is_needed || self.reads_ahead && is_sharp && self.is_resting {
            pages.extend(visible.clone());
        }
        if is_needed && document.page_texts.has_room() {
            let count = document.viewer.layout().pages().len() as u32;
            let row = 1 + u32::from(document.viewer.arrangement().pairs);
            pages.extend(visible.end..count.min(visible.end + row));
            pages.extend((visible.start.saturating_sub(row)..visible.start).rev());
        }
        pages.retain(|&page| document.page_texts.get(page).is_none());
        if pages != self.wanted_texts {
            #[cfg(feature = "bench")]
            if let Some(bench) = self.bench.as_mut().filter(|_| !pages.is_empty()) {
                bench.text_wanted();
            }
            let map = document.edits.map();
            let sources: Vec<u32> = pages.iter().filter_map(|&page| map.in_file(page)).collect();
            document.page_reader.want(&sources);
            self.wanted_texts = pages;
        }
    }

    pub(super) fn text_arrived(
        &mut self,
        generation: u64,
        page: u32,
        text: Arc<SelectableText>,
        links: PageLinks,
    ) {
        let Some(document) = self.document_of(generation) else {
            return;
        };
        document.page_reader.arrived(page);
        let Some(page) = document.edits.map().shown(page) else {
            // It has been deleted meanwhile. Once it is back, somebody asks for it again.
            return;
        };
        let (layout, viewport) = document.layout_and_viewport();
        let mut in_view = layout.pages_in(viewport).map(|p| p.index);
        let first = in_view.next().unwrap_or(0);
        let in_view = first..in_view.last().unwrap_or(first) + 1;
        let is_in_view = in_view.contains(&page);
        document.page_texts.insert(page, text, links, in_view);
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.text_arrived();
        }
        self.texts_changed();
        let is_awaited = self.selector.awaited().any(|p| p == page);
        let is_selected = self
            .selector
            .span()
            .is_some_and(|s| s.on_page(page).is_some());
        self.selection_changed |= is_awaited || is_in_view && is_selected;
        // The list no longer says what is missing.
        self.wanted_texts.retain(|&p| p != page);
        self.update_hover();
        self.follow_click();
        self.go_on_marking();
    }

    /// Has the window ask again what is under the mouse.
    pub(super) fn texts_changed(&mut self) {
        self.text_version = self.text_version.wrapping_add(1);
        if let Some(ui) = self.ui.upgrade() {
            ui.set_text_version(self.text_version);
        }
    }

    /// Copies the selected text; the clipboard gets it as soon as it has been read.
    pub(super) fn copy(&mut self) {
        let (Some(document), Some(span)) = (&self.document, self.selector.span()) else {
            return;
        };
        // Whoever presses the keys again because nothing seems to happen must not start anew.
        if self.copying.as_ref().is_some_and(|c| c.span == Some(span)) {
            return;
        }
        let pages = span.start.page..=span.end.page;
        let known = document.page_texts.in_range(pages.clone()).collect();
        let (source, map) = (Arc::clone(&document.source), document.edits.map());
        let id = self
            .copier
            .copy(source, Arc::clone(map), span, known, self.outbox.clone());
        self.copying(id, Some(span), pages.end() - pages.start() + 1);
    }

    /// Copies a text that is at hand.
    pub(super) fn copy_text(&mut self, text: String) {
        let id = self.copier.copy_text(text, self.outbox.clone());
        self.copying(id, None, 1);
    }

    /// Notes that the copy of this number has begun, and tells the user if it takes long.
    fn copying(&mut self, id: u64, span: Option<Span>, pages: u32) {
        let replaced = self.copying.replace(Copying {
            id,
            span,
            pages,
            is_announced: false,
        });
        if replaced.is_some_and(|c| c.is_announced) {
            // The new copy may be done too soon to say anything, and this would stay for good.
            self.show_notice("", None);
        }
        Timer::single_shot(PATIENCE, move || {
            with_app(|app| {
                if let Some(copying) = app.copying.as_mut().filter(|c| c.id == id) {
                    copying.is_announced = true;
                    let text = format!("Copying {} … Press Esc to cancel", in_pages(copying.pages));
                    app.show_notice(&text, None);
                }
            });
        });
    }

    fn stop_copying(&mut self) {
        self.copier.cancel();
        self.copying = None;
    }

    pub(super) fn copied(&mut self, id: u64, result: Result<Copied, CopyError>) {
        let Some(copying) = self.copying.take_if(|c| c.id == id) else {
            return;
        };
        #[cfg(feature = "bench")]
        if let Some(bench) = &mut self.bench {
            bench.copied();
        }
        let text = match result {
            Err(e) => e.to_string(),
            Ok(c) if c.is_mostly_unknown => {
                "Copied, but most of this text cannot be read: the document does not say \
                 which characters its font shows"
                    .into()
            }
            Ok(Copied { failed: 1, .. }) => "Copied, but one page could not be read".into(),
            Ok(Copied { failed, .. }) if failed > 1 => {
                format!("Copied, but {failed} pages could not be read")
            }
            Ok(_) if copying.is_announced => format!("Copied {}", in_pages(copying.pages)),
            Ok(_) => return,
        };
        self.notify(&text);
    }

    /// Shows a short message for a while.
    pub(super) fn notify(&mut self, text: &str) {
        self.show_notice(text, Some(NOTICE));
    }

    /// Shows a short message, for good if no time is given.
    pub(super) fn show_notice(&mut self, text: &str, time: Option<Duration>) {
        // The check of all frames does not know what is below it.
        #[cfg(feature = "pixel-check")]
        if self.check.is_some() {
            return;
        }
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_notice(text.into());
        self.notice.stop();
        if let Some(time) = time {
            let ui = self.ui.clone();
            self.notice.start(TimerMode::SingleShot, time, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.set_notice("".into());
                }
            });
        }
    }
}
