//! Markings of text and notes: those that the opened file has, those that the user has made, and the
//! colors to choose from.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use blatt_doc::{AnnotationId, Annotations};
use blatt_pdf::{Annotation, Comment, Existing, MarkupKind, Revised};

/// What the user has in hand to put something on a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Mark(MarkupKind),
    Note,
}

impl Tool {
    /// Returns the tool that makes annotations like this one.
    pub fn of(annotation: &Annotation) -> Self {
        match annotation {
            Annotation::Markup(markup) => Self::Mark(markup.kind),
            _ => Self::Note,
        }
    }

    /// Returns what its annotations are called in the window.
    pub fn name(self) -> &'static str {
        match self {
            Self::Mark(MarkupKind::Highlight) => "Highlight",
            Self::Mark(MarkupKind::Underline) => "Underline",
            Self::Mark(MarkupKind::StrikeOut) => "Strikeout",
            Self::Mark(MarkupKind::Squiggly) => "Wavy underline",
            Self::Note => "Note",
        }
    }
}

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

    /// Returns red, green and blue. Text has to shine through a highlight and to be read on a note,
    /// while a line has to stand out from a white page.
    pub fn rgb(self, tool: Tool) -> [u8; 3] {
        match (tool, self) {
            (Tool::Mark(MarkupKind::Highlight) | Tool::Note, Self::Yellow) => [255, 230, 51],
            (Tool::Mark(MarkupKind::Highlight) | Tool::Note, Self::Green) => [153, 235, 140],
            (Tool::Mark(MarkupKind::Highlight) | Tool::Note, Self::Blue) => [140, 209, 255],
            (Tool::Mark(MarkupKind::Highlight) | Tool::Note, Self::Red) => [255, 166, 166],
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
    pub note: Ink,
}

impl Default for Inks {
    fn default() -> Self {
        Self {
            highlight: Ink::Yellow,
            underline: Ink::Blue,
            strike_out: Ink::Red,
            note: Ink::Yellow,
        }
    }
}

impl Inks {
    pub fn get(self, tool: Tool) -> Ink {
        match tool {
            Tool::Mark(MarkupKind::Highlight) => self.highlight,
            Tool::Mark(MarkupKind::Underline | MarkupKind::Squiggly) => self.underline,
            Tool::Mark(MarkupKind::StrikeOut) => self.strike_out,
            Tool::Note => self.note,
        }
    }

    pub fn set(&mut self, tool: Tool, ink: Ink) {
        *match tool {
            Tool::Mark(MarkupKind::Highlight) => &mut self.highlight,
            Tool::Mark(MarkupKind::Underline | MarkupKind::Squiggly) => &mut self.underline,
            Tool::Mark(MarkupKind::StrikeOut) => &mut self.strike_out,
            Tool::Note => &mut self.note,
        } = ink;
    }
}

/// A marking or a note as the document has it now.
#[derive(Debug, Clone)]
pub struct Mark<'a> {
    pub id: AnnotationId,
    pub annotation: Cow<'a, Annotation>,
    /// What the opened file says about it, unless the user has made it.
    pub existing: Option<&'a Existing>,
    /// Whether the user has changed what it says.
    pub is_reworded: bool,
}

impl Mark<'_> {
    pub fn tool(&self) -> Tool {
        Tool::of(&self.annotation)
    }

    pub fn is_note(&self) -> bool {
        self.tool() == Tool::Note
    }

    pub fn is_locked(&self) -> bool {
        self.existing.is_some_and(|existing| existing.is_locked)
    }

    /// Returns whether nobody is to change what it says.
    pub fn is_text_locked(&self) -> bool {
        self.is_locked()
            || self
                .existing
                .is_some_and(|existing| existing.is_text_locked)
    }

    /// Returns what somebody has written in it or about it; empty if that is nothing.
    pub fn text(&self) -> &Arc<str> {
        self.annotation.text()
    }

    /// Returns who has written that; empty if nobody knows.
    pub fn author(&self) -> &str {
        self.existing.map_or("", |existing| &existing.author)
    }

    /// Returns what other people have written about it. What only its window says goes with its old
    /// text.
    pub fn answers(&self) -> impl Iterator<Item = &Comment> {
        let answers = self.existing.iter().flat_map(|existing| &existing.answers);
        answers.filter(|answer| !(self.is_reworded && answer.is_in_window))
    }

    /// Returns whether there is something to read behind it.
    pub fn is_readable(&self) -> bool {
        self.is_note() || !self.text().is_empty() || self.answers().next().is_some()
    }

    /// Returns what the user would lose with it besides what they mean to delete. Nobody has to be
    /// told about what they have just written.
    pub fn losses(&self) -> impl Iterator<Item = &str> {
        let own = Some(&**self.text());
        let own = own.filter(|text| !self.is_note() && self.existing.is_some() && !text.is_empty());
        let answers = self.answers().map(|answer| &*answer.text);
        own.into_iter().chain(answers)
    }

    /// Returns whether a point belongs to it. A note is at least `least` points wide and high for
    /// that, so that it can be hit on a small page.
    fn contains(&self, x: f32, y: f32, least: f32) -> bool {
        match &*self.annotation {
            Annotation::Markup(markup) => markup.areas.iter().any(|area| area.contains(x, y)),
            other => other.bounds().is_some_and(|[left, top, right, bottom]| {
                let is_near = |at: f32, from: f32, to: f32| {
                    (at - (from + to) / 2.0).abs() <= (to - from).max(least) / 2.0
                };
                is_near(x, left, right) && is_near(y, top, bottom)
            }),
        }
    }
}

/// Returns the markings and notes that can be seen on a page of the opened file, in the order in
/// which they are drawn. `in_file` are those that it has had there, and `annotations` what has
/// changed.
pub fn on_page<'a>(
    page: u32,
    in_file: &'a [Existing],
    annotations: &'a Annotations,
) -> Vec<Mark<'a>> {
    let revision = |existing: &Existing| annotations.revision(page, existing.index as u32);
    let deleted = in_file.iter();
    let deleted = deleted.filter(|existing| revision(existing) == Some(&Revised::Deleted));
    // Those that are one with a deleted one are gone as well.
    let deleted: HashSet<usize> = deleted.flat_map(|e| e.group.iter().copied()).collect();
    let old = in_file.iter().filter(|e| !deleted.contains(&e.index));
    let old = old.map(|existing| Mark {
        id: AnnotationId::InFile {
            page,
            index: existing.index as u32,
        },
        annotation: match revision(existing) {
            Some(Revised::Edited(edit)) => Cow::Owned(existing.annotation.edited(edit)),
            _ => Cow::Borrowed(&existing.annotation),
        },
        existing: Some(existing),
        is_reworded: matches!(revision(existing), Some(Revised::Edited(edit)) if edit.text.is_some()),
    });
    let new = annotations.added().filter(|(_, new)| new.page == page);
    let new = new.map(|(id, new)| Mark {
        id,
        annotation: Cow::Borrowed(&new.annotation),
        existing: None,
        is_reworded: false,
    });
    old.chain(new).collect()
}

/// Returns the topmost marking or note at a point of its page in the opened file. Notes can be hit
/// as if they were at least `least` points wide and high.
pub fn at<'m, 'a>(marks: &'m [Mark<'a>], x: f32, y: f32, least: f32) -> Option<&'m Mark<'a>> {
    let find = |least| marks.iter().rev().find(|mark| mark.contains(x, y, least));
    // What is right there counts more than what is close to it.
    find(0.0).or_else(|| find(least))
}

/// Describes the selected markings and notes for the user.
pub fn describe(marks: &[Mark<'_>]) -> String {
    match marks {
        [] => String::new(),
        [mark] if mark.is_readable() && !mark.is_note() => {
            format!("{} with a comment selected", mark.tool().name())
        }
        [mark] => format!("{} selected", mark.tool().name()),
        marks => format!("{} markings selected", marks.len()),
    }
}

#[cfg(test)]
pub mod tests {
    use blatt_doc::{
        AddAnnotations, DeleteAnnotations, EditAnnotations, History, NewAnnotation, Pages, State,
    };
    use blatt_pdf::{Edit, Markup, Note, Quad};

    use super::*;

    pub fn marking(kind: MarkupKind, area: Quad, color: [u8; 3]) -> Annotation {
        Annotation::Markup(Markup::new(kind, [area], color))
    }

    fn existing(index: usize, left: f32, group: &[usize], comments: &[&str]) -> Existing {
        let area = Quad::upright(left, 0.0, left + 10.0, 10.0);
        Existing {
            index,
            annotation: marking(MarkupKind::Underline, area, [1, 2, 3]),
            opacity: 1.0,
            is_drawn: true,
            is_locked: false,
            is_text_locked: false,
            author: "".into(),
            answers: comments
                .iter()
                .map(|&text| Comment {
                    author: "".into(),
                    text: text.into(),
                    is_in_window: text.starts_with("Window"),
                })
                .collect(),
            group: group.into(),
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
            at(&marks, x, 5.0, 0.0).map(|mark| mark.id)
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
        ];
        let mut history = History::new(State::new(Pages::from_count(2)));
        let seen = |history: &History<State>| -> Vec<(AnnotationId, [u8; 3])> {
            let marks = on_page(1, &in_file_, &history.state().annotations);
            marks.iter().map(|m| (m.id, m.annotation.color())).collect()
        };
        let old = [1, 2, 3];
        assert_eq!(seen(&history), [0, 1, 3].map(|i| (in_file(i), old)));
        let green = [4, 5, 6];
        history.execute(Box::new(EditAnnotations::recolor([(in_file(3), green)])));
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
            let on_highlight = light(ink.rgb(Tool::Mark(MarkupKind::Highlight))) + 0.05;
            let on_highlight = on_highlight / 0.05;
            assert!(on_highlight >= 7.0, "{ink:?}: {on_highlight}");
            let on_paper = 1.05 / (light(ink.rgb(Tool::Mark(MarkupKind::Underline))) + 0.05);
            assert!(on_paper >= 2.4, "{ink:?}: {on_paper}");
        }
        let mut inks = Inks::default();
        for tool in [Tool::Mark(MarkupKind::StrikeOut), Tool::Note] {
            inks.set(tool, Ink::Green);
            assert_eq!(inks.get(tool), Ink::Green);
        }
        assert_eq!(inks.get(Tool::Mark(MarkupKind::Highlight)), Ink::Yellow);
    }

    #[test]
    fn a_small_note_is_as_easy_to_hit_as_a_large_one() {
        let note = |x: f32| NewAnnotation {
            page: 1,
            annotation: Annotation::Note(Note::new([x, 100.0], [9; 3], "")),
        };
        let mut history = History::new(State::new(Pages::from_count(2)));
        history.execute(Box::new(AddAnnotations::new([note(100.0), note(125.0)])));
        let marks = on_page(1, &[], &history.state().annotations);
        let hit = |x: f32, least: f32| at(&marks, x, 110.0, least).map(|mark| mark.id);
        let [first, second] = [0, 1].map(AnnotationId::New);
        assert_eq!((hit(101.0, 0.0), hit(99.0, 0.0)), (Some(first), None));
        assert_eq!((hit(99.0, 30.0), hit(94.0, 30.0)), (Some(first), None));
        // Between the two, and on the first one although the second one reaches there.
        assert_eq!(
            (hit(122.5, 30.0), hit(119.0, 60.0)),
            (Some(second), Some(first))
        );
    }

    #[test]
    fn only_what_others_have_written_is_a_loss() {
        let mut commented = existing(0, 0.0, &[0], &["Answer"]);
        commented.annotation = commented.annotation.edited(&Edit::rewritten("Comment"));
        let note = Existing {
            index: 1,
            annotation: Annotation::Note(Note::new([50.0, 0.0], [9; 3], "Note")),
            ..commented.clone()
        };
        let in_file = [commented, note];
        let mut history = History::new(State::new(Pages::from_count(2)));
        history.execute(Box::new(AddAnnotations::new([NewAnnotation {
            page: 1,
            annotation: in_file[0].annotation.clone(),
        }])));
        let marks = on_page(1, &in_file, &history.state().annotations);
        let losses: Vec<Vec<&str>> = marks.iter().map(|mark| mark.losses().collect()).collect();
        assert_eq!(losses, [vec!["Comment", "Answer"], vec!["Answer"], vec![]]);
        assert!(marks.iter().all(Mark::is_readable));
        assert_eq!(describe(&marks[1..2]), "Note selected");
    }

    #[test]
    fn what_only_the_window_says_goes_with_the_old_text() {
        let in_file_ = [existing(0, 0.0, &[0], &["Window", "Answer"])];
        let mut history = History::new(State::new(Pages::from_count(2)));
        let said = |history: &History<State>| -> Vec<String> {
            let marks = on_page(1, &in_file_, &history.state().annotations);
            marks[0].losses().map(str::to_owned).collect()
        };
        let green = EditAnnotations::recolor([(in_file(0), [9; 3])]);
        history.execute(Box::new(green));
        assert_eq!(said(&history), ["Window", "Answer"]);
        let other = EditAnnotations::new([(in_file(0), Edit::rewritten("Other"))]);
        history.execute(Box::new(other));
        assert_eq!(said(&history), ["Other", "Answer"]);
        history.undo();
        assert_eq!(said(&history), ["Window", "Answer"]);
    }
}
