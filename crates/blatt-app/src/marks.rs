//! Markings of text: those that the opened file has, those that the user has made, and the colors
//! to choose from.

use std::borrow::Cow;
use std::collections::HashSet;

use blatt_doc::{AnnotationId, Annotations};
use blatt_pdf::{Annotation, Existing, Markup, MarkupKind, Revised};

/// A color to mark with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Yellow,
    Green,
    Blue,
    Red,
}

impl Ink {
    pub const ALL: [Self; 4] = [Self::Yellow, Self::Green, Self::Blue, Self::Red];

    /// Returns red, green and blue. Text has to shine through a highlight, while a line has to
    /// stand out from a white page.
    pub fn rgb(self, kind: MarkupKind) -> [u8; 3] {
        match (kind, self) {
            (MarkupKind::Highlight, Self::Yellow) => [255, 230, 51],
            (MarkupKind::Highlight, Self::Green) => [153, 235, 140],
            (MarkupKind::Highlight, Self::Blue) => [140, 209, 255],
            (MarkupKind::Highlight, Self::Red) => [255, 166, 166],
            (_, Self::Yellow) => [224, 148, 0],
            (_, Self::Green) => [20, 148, 61],
            (_, Self::Blue) => [26, 102, 242],
            (_, Self::Red) => [224, 31, 31],
        }
    }

    /// Returns what it is called in the window.
    pub fn name(self) -> &'static str {
        match self {
            Self::Yellow => "Yellow",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Red => "Red",
        }
    }
}

/// The color of each tool, which is the last one that the user has chosen for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inks {
    pub highlight: Ink,
    pub underline: Ink,
    pub strike_out: Ink,
}

impl Default for Inks {
    fn default() -> Self {
        Self {
            highlight: Ink::Yellow,
            underline: Ink::Blue,
            strike_out: Ink::Red,
        }
    }
}

impl Inks {
    pub fn get(self, kind: MarkupKind) -> Ink {
        match kind {
            MarkupKind::Highlight => self.highlight,
            MarkupKind::Underline | MarkupKind::Squiggly => self.underline,
            MarkupKind::StrikeOut => self.strike_out,
        }
    }

    pub fn set(&mut self, kind: MarkupKind, ink: Ink) {
        *match kind {
            MarkupKind::Highlight => &mut self.highlight,
            MarkupKind::Underline | MarkupKind::Squiggly => &mut self.underline,
            MarkupKind::StrikeOut => &mut self.strike_out,
        } = ink;
    }
}

/// Returns what a marking of this kind is called in the window.
pub fn name(kind: MarkupKind) -> &'static str {
    match kind {
        MarkupKind::Highlight => "Highlight",
        MarkupKind::Underline => "Underline",
        MarkupKind::StrikeOut => "Strikeout",
        MarkupKind::Squiggly => "Wavy underline",
    }
}

/// A marking as the document has it now.
#[derive(Debug, Clone)]
pub struct Mark<'a> {
    pub id: AnnotationId,
    pub markup: Cow<'a, Markup>,
    /// What the opened file says about it, unless the user has made it.
    pub existing: Option<&'a Existing>,
}

impl Mark<'_> {
    pub fn is_locked(&self) -> bool {
        self.existing.is_some_and(|existing| existing.is_locked)
    }

    /// Returns what people have written about it.
    pub fn comments(&self) -> &[String] {
        self.existing.map_or(&[], |existing| &existing.comments)
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        self.markup.areas.iter().any(|area| area.contains(x, y))
    }
}

/// Returns the markings that can be seen on a page of the opened file, in the order in which they
/// are drawn. `in_file` are those that it has had there, and `annotations` what has changed.
pub fn on_page<'a>(
    page: u32,
    in_file: &'a [Existing],
    annotations: &'a Annotations,
) -> Vec<Mark<'a>> {
    let revision = |existing: &Existing| annotations.revision(page, existing.index as u32);
    let deleted = in_file.iter();
    let deleted = deleted.filter(|existing| revision(existing) == Some(Revised::Deleted));
    // Those that are one with a deleted one are gone as well.
    let deleted: HashSet<usize> = deleted.flat_map(|e| e.group.iter().copied()).collect();
    let old = in_file.iter().filter_map(|existing| {
        let Annotation::Markup(markup) = &existing.annotation else {
            return None;
        };
        let markup = match revision(existing) {
            Some(Revised::Recolored(color)) => Cow::Owned(Markup {
                color,
                ..markup.clone()
            }),
            // Nobody can click on what hayro does not draw.
            _ if !existing.is_drawn => return None,
            _ => Cow::Borrowed(markup),
        };
        let index = existing.index as u32;
        (!deleted.contains(&existing.index)).then_some(Mark {
            id: AnnotationId::InFile { page, index },
            markup,
            existing: Some(existing),
        })
    });
    let new = annotations.added().filter(|(_, new)| new.page == page);
    let new = new.filter_map(|(id, new)| match &new.annotation {
        Annotation::Markup(markup) => Some(Mark {
            id,
            markup: Cow::Borrowed(markup),
            existing: None,
        }),
        _ => None,
    });
    old.chain(new).collect()
}

/// Returns the topmost marking at a point of its page in the opened file.
pub fn at<'m, 'a>(marks: &'m [Mark<'a>], x: f32, y: f32) -> Option<&'m Mark<'a>> {
    marks.iter().rev().find(|mark| mark.contains(x, y))
}

/// Describes the selected markings for the user.
pub fn describe(marks: &[Mark<'_>]) -> String {
    let commented = marks.iter().filter(|mark| !mark.comments().is_empty());
    match (marks, commented.count()) {
        ([], _) => String::new(),
        ([mark], 0) => format!("{} selected", name(mark.markup.kind)),
        ([mark], _) => format!("{} with a comment selected", name(mark.markup.kind)),
        (marks, _) => format!("{} markings selected", marks.len()),
    }
}

#[cfg(test)]
pub mod tests {
    use blatt_doc::{
        AddAnnotations, DeleteAnnotations, History, NewAnnotation, Pages, RecolorAnnotations, State,
    };
    use blatt_pdf::Quad;

    use super::*;

    pub fn marking(kind: MarkupKind, area: Quad, color: [u8; 3]) -> Annotation {
        let areas = [area].into();
        Annotation::Markup(Markup { kind, areas, color })
    }

    fn existing(index: usize, left: f32, group: &[usize], comments: &[&str]) -> Existing {
        let area = Quad::upright(left, 0.0, left + 10.0, 10.0);
        Existing {
            index,
            annotation: marking(MarkupKind::Underline, area, [1, 2, 3]),
            opacity: 1.0,
            is_drawn: true,
            is_locked: false,
            comments: comments.iter().map(|&text| text.into()).collect(),
            group: group.to_vec(),
        }
    }

    const fn in_file(index: u32) -> AnnotationId {
        AnnotationId::InFile { page: 1, index }
    }

    #[test]
    fn the_topmost_marking_is_the_last_one() {
        let in_file_ = [
            existing(0, 0.0, &[0], &[]),
            existing(4, 5.0, &[4], &["Why?"]),
        ];
        let mut history = History::new(State::new(Pages::from_count(2)));
        let ids = |history: &History<State>, x: f32| {
            let marks = on_page(1, &in_file_, &history.state().annotations);
            at(&marks, x, 5.0).map(|mark| mark.id)
        };
        assert_eq!(ids(&history, 2.0), Some(in_file(0)));
        assert_eq!(ids(&history, 7.0), Some(in_file(4)));
        assert_eq!(ids(&history, 17.0), None);
        let area = Quad::upright(6.0, 0.0, 20.0, 10.0);
        let annotation = marking(MarkupKind::Highlight, area, [9; 3]);
        history.execute(Box::new(AddAnnotations::new([
            NewAnnotation {
                page: 1,
                annotation: annotation.clone(),
            },
            NewAnnotation {
                page: 0,
                annotation,
            },
        ])));
        assert_eq!(ids(&history, 7.0), Some(AnnotationId::New(0)));
        history.execute(Box::new(DeleteAnnotations::new([AnnotationId::New(0)])));
        assert_eq!(ids(&history, 7.0), Some(in_file(4)));
    }

    #[test]
    fn markings_change_together_with_the_document() {
        // The first two are one marking for other programs.
        let in_file_ = [
            existing(0, 0.0, &[0, 1, 2], &["Comment"]),
            existing(1, 20.0, &[0, 1, 2], &["Comment"]),
            existing(3, 40.0, &[3], &[]),
            Existing {
                is_drawn: false,
                ..existing(5, 60.0, &[5], &[])
            },
        ];
        let mut history = History::new(State::new(Pages::from_count(2)));
        let seen = |history: &History<State>| -> Vec<(AnnotationId, [u8; 3])> {
            let marks = on_page(1, &in_file_, &history.state().annotations);
            marks.iter().map(|m| (m.id, m.markup.color)).collect()
        };
        let old = [1, 2, 3];
        assert_eq!(seen(&history), [0, 1, 3].map(|i| (in_file(i), old)));
        let green = [4, 5, 6];
        history.execute(Box::new(RecolorAnnotations::new([(in_file(3), green)])));
        history.execute(Box::new(DeleteAnnotations::new([in_file(1)])));
        assert_eq!(seen(&history), [(in_file(3), green)]);
        assert!(on_page(0, &[], &history.state().annotations).is_empty());
    }

    #[test]
    fn a_comment_is_mentioned() {
        let in_file = [
            existing(0, 0.0, &[0], &[]),
            existing(4, 5.0, &[4], &["Why?"]),
        ];
        let annotations = Annotations::default();
        let marks = on_page(1, &in_file, &annotations);
        assert_eq!(describe(&marks[..1]), "Underline selected");
        assert_eq!(describe(&marks[1..]), "Underline with a comment selected");
        assert_eq!(describe(&marks), "2 markings selected");
        assert_eq!(describe(&[]), "");
    }

    #[test]
    fn colors_can_be_told_apart_and_read() {
        // The share of light that a color gives back, as the rules for readable web pages have it.
        let light = |rgb: [u8; 3]| {
            let linear = |share: u8| {
                let share = f64::from(share) / 255.0;
                match share <= 0.04045 {
                    true => share / 12.92,
                    false => ((share + 0.055) / 1.055).powf(2.4),
                }
            };
            0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
        };
        for ink in Ink::ALL {
            // Black text on a highlight, and a line on white paper.
            let on_highlight = (light(ink.rgb(MarkupKind::Highlight)) + 0.05) / 0.05;
            assert!(on_highlight >= 7.0, "{ink:?}: {on_highlight}");
            let on_paper = 1.05 / (light(ink.rgb(MarkupKind::Underline)) + 0.05);
            assert!(on_paper >= 2.4, "{ink:?}: {on_paper}");
        }
        let mut inks = Inks::default();
        inks.set(MarkupKind::StrikeOut, Ink::Green);
        assert_eq!(inks.get(MarkupKind::StrikeOut), Ink::Green);
        assert_eq!(inks.get(MarkupKind::Highlight), Ink::Yellow);
    }
}
