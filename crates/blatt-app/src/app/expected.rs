//! The picture that the pixel check expects.

use blatt_view::{PixelBuffer, Rect};
use slint::ComponentHandle;

use super::App;
use crate::search::Search;

impl App {
    /// Draws what the window should show, as far as that is known.
    pub(super) fn expected_picture(&mut self) -> Option<crate::check::Expected> {
        /// Logical pixels at the right and lower edge that belong to the scroll bars.
        const SCROLL_BAR: f64 = 14.0;

        let ui = self.ui.upgrade()?;
        let document = self.document.as_mut()?;
        let rgb = |c: slint::Color| [c.red(), c.green(), c.blue()];
        let theme = ui.global::<crate::ui::Theme>();
        let size = ui.window().size();
        let mut out = crate::check::Expected::new(size.width as usize, size.height as usize);
        out.highlights = self.highlights.forms();

        // What a page covers beyond its area.
        let shadow = f64::from(self.view.scale).ceil();
        let clip = Rect::new(
            f64::from(ui.get_view_x()).round(),
            f64::from(ui.get_view_y()).round(),
            self.view.width,
            self.view.height,
        );
        let viewport = document.viewer.viewport();
        let frame = document.viewer.frame();
        let in_window = |r: Rect| Rect {
            x: r.x - viewport.x + clip.x,
            y: r.y - viewport.y + clip.y,
            ..r
        };
        out.fill(clip, clip, rgb(theme.get_desk()));
        for page in &frame.pages {
            out.ignore(in_window(page.rect.inflate(shadow, shadow)));
            out.page(in_window(page.rect), clip);
        }
        for tile in &frame.tiles {
            out.tile(tile, in_window(tile.dst), clip);
        }
        // The field that somebody is filling in is a picture of its own above the tiles.
        let in_document = |area: crate::Area| {
            let [x, y, width, height] = [area.x, area.y, area.width, area.height].map(f64::from);
            Rect::new(x + self.origin.x, y + self.origin.y, width, height)
        };
        if ui.get_shows_field_picture() {
            let picture = ui.get_field_picture();
            let area = in_window(in_document(ui.get_field_picture_area()));
            let pixels = picture.to_rgba8_premultiplied();
            let is_sharp = f64::from(picture.size().width) == area.width
                && f64::from(picture.size().height) == area.height;
            match pixels.filter(|_| is_sharp) {
                Some(pixels) => {
                    out.overlay(area, clip, pixels.as_bytes(), pixels.width() as usize);
                }
                // After a zoom it is stretched for a moment.
                None => out.ignore_within(area.inflate(1.0, 1.0), clip),
            }
        }
        let pages = frame.pages.first().zip(frame.pages.last());
        let visible = pages.map_or(0..0, |(first, last)| first.index..last.index + 1);
        let tint = theme.get_field();
        for spot in self.field_spots(&visible) {
            out.shows_fields = true;
            let area = in_window(in_document(spot.area));
            if !spot.locked {
                out.blend(area, clip, rgb(tint), f32::from(tint.alpha()) / 255.0);
            }
        }
        let document = self.document.as_ref()?;
        let hits = |page| self.search.as_ref().and_then(|s| s.matches(page));
        for page in &frame.pages {
            let turn = crate::turns::Turn::of(document.edits.pages(), page);
            let area = |r: &blatt_text::Rect| {
                let on_page = crate::strips::on_pixels(r, page, turn);
                in_window(Rect {
                    x: page.rect.x + on_page.x,
                    y: page.rect.y + on_page.y,
                    ..on_page
                })
            };
            let mut mark = |r: Rect, color: slint::Color| {
                let Some(on_page) = clip.intersection(&in_window(page.rect)) else {
                    return;
                };
                out.blend(r, on_page, rgb(color), f32::from(color.alpha()) / 255.0);
            };
            let current = self.search.as_ref().and_then(Search::current);
            let current = current.filter(|hit| hit.page == page.index);
            if let Some(matches) = hits(page.index) {
                let skip = current.map_or(0..0, |hit| matches.match_range(hit.index));
                for (i, r) in matches.rects().iter().enumerate() {
                    if !skip.contains(&i) {
                        mark(area(r), theme.get_hit());
                    }
                }
            }
            if current.is_some() {
                let rects = self.search.as_ref().map_or(&[][..], Search::current_rects);
                rects
                    .iter()
                    .for_each(|r| mark(area(r), theme.get_current_hit()));
                // Only the frame is left out, whose rounded corners are hard to predict.
                let frame = (2.0 * f64::from(self.view.scale)).ceil() + 1.0;
                for r in rects.iter().map(area) {
                    let outer = r.inflate(frame, frame);
                    for side in [
                        Rect::new(outer.x, outer.y, outer.width, frame),
                        Rect::new(outer.x, r.bottom(), outer.width, frame),
                        Rect::new(outer.x, outer.y, frame, outer.height),
                        Rect::new(r.right(), outer.y, frame, outer.height),
                    ] {
                        out.ignore_within(side, clip);
                    }
                }
            }
            // Worked out anew, so that a selection the window has missed is noticed.
            let chars = self.selector.span().and_then(|s| s.on_page(page.index));
            let text = document.page_texts.get(page.index);
            let areas = chars.zip(text).map(|(chars, text)| text.areas(chars));
            for r in areas.iter().flatten() {
                let color = ui.get_selection_tint();
                if let Some(on_page) = clip.intersection(&in_window(page.rect)) {
                    let alpha = f32::from(color.alpha()) / 255.0;
                    out.blend(area(r), on_page, rgb(color), alpha);
                }
            }
        }

        // The caret comes and goes, and the frame around the field has round corners.
        if ui.get_fills_field() {
            out.fills_field = true;
            let field = in_window(in_document(ui.get_active_field().area));
            let wide = (2.0 * f64::from(self.view.scale)).ceil() + 1.0;
            for side in [
                Rect::new(
                    field.x - wide,
                    field.y - wide,
                    field.width + 2.0 * wide,
                    wide,
                ),
                Rect::new(
                    field.x - wide,
                    field.bottom(),
                    field.width + 2.0 * wide,
                    wide,
                ),
                Rect::new(field.x - wide, field.y, wide, field.height),
                Rect::new(field.right(), field.y, wide, field.height),
            ] {
                out.ignore_within(side, clip);
            }
            use slint::Model;
            let selected = ui.get_field_selection();
            let covered = selected.iter().chain([ui.get_field_caret()]);
            for area in covered.filter(|_| ui.get_shows_field_caret()) {
                out.ignore_within(in_window(in_document(area)).inflate(1.0, 1.0), clip);
            }
        }

        // The corners of the frames around selected markings are hard to predict.
        let width = (2.0 * f64::from(self.view.scale)).ceil() + 1.0;
        let frames = self.mark_frames(&visible);
        let document = self.document.as_ref()?;
        out.shows_markings = !frames.is_empty();
        for r in frames.into_iter().map(in_window) {
            let outer = r.inflate(1.0, 1.0);
            for side in [
                Rect::new(outer.x, outer.y, outer.width, width + 1.0),
                Rect::new(
                    outer.x,
                    outer.bottom() - width - 1.0,
                    outer.width,
                    width + 1.0,
                ),
                Rect::new(outer.x, outer.y, width + 1.0, outer.height),
                Rect::new(
                    outer.right() - width - 1.0,
                    outer.y,
                    width + 1.0,
                    outer.height,
                ),
            ] {
                out.ignore_within(side, clip);
            }
        }

        // The card of a note is somewhere beside it, as wide as this with its shadow, and as high as
        // the view at most.
        let wide = 340.0 * f64::from(self.view.scale);
        if ui.get_shows_card() {
            let note = ui.get_card_subject();
            let (left, width) = (f64::from(note.x), f64::from(note.width));
            let band = Rect::new(
                clip.x + left - wide,
                clip.y,
                width + 2.0 * wide,
                clip.height,
            );
            out.ignore_within(band, clip);
        }
        if ui.get_shows_loose_note() {
            let [x, y, width, height] = {
                let note = ui.get_loose_note();
                [note.x, note.y, note.width, note.height].map(f64::from)
            };
            let note = Rect::new(x + self.origin.x, y + self.origin.y, width, height);
            out.ignore_within(in_window(note).inflate(1.0, 1.0), clip);
        }
        out.shows_notes = ui.get_shows_card() || ui.get_shows_loose_note();

        let list = Rect::new(
            f64::from(ui.get_list_x()).round(),
            f64::from(ui.get_list_y()).round(),
            f64::from(ui.get_list_width()).round(),
            f64::from(ui.get_list_height()).round(),
        );
        let offset = self.sidebar.thumb_offset();
        for page in self.sidebar.pictured_pages() {
            if let (Some(cell), Some(picture)) =
                (document.thumbs.cell(page), document.thumbs.picture(page))
                // That of a page that has just been turned is stretched to its new place.
                && f64::from(picture.width) == cell.image.width
            {
                let area = Rect {
                    x: cell.image.x + list.x,
                    y: cell.image.y + list.y - offset,
                    ..cell.image
                };
                out.image(area, list, picture.pixels.bytes(), picture.width as usize);
            }
        }

        let bar = (SCROLL_BAR * f64::from(self.view.scale)).ceil();
        out.ignore(Rect::new(list.right() - bar, list.y, bar, list.height));
        out.ignore(Rect::new(clip.right() - bar, clip.y, bar, clip.height));
        out.ignore(Rect::new(clip.x, clip.bottom() - bar, clip.width, bar));
        out.lists_matches = ui.get_match_count() > 0 && self.sidebar.shows_matches();
        out.shows_target = !ui.get_link_target().is_empty();
        if out.shows_target {
            let label = ui.get_link_target_area();
            let [x, y, width, height] =
                [label.x, label.y, label.width, label.height].map(f64::from);
            out.ignore(Rect::new(x, y, width, height).inflate(1.0, 1.0));
        }
        Some(out)
    }
}
