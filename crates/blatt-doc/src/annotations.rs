//! What the user has changed about the annotations of a document.
//!
//! They belong to the pages of the opened file, whatever becomes of these: a page that moves
//! takes them along, and one that is deleted and comes back still has them.

use std::collections::{BTreeMap, BTreeSet};

use blatt_pdf::{Annotation, Edit, MarkupKind, Revised};

use crate::{Change, Command, State};

/// Identifies an annotation as long as the document is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnnotationId {
    /// One that the opened file has.
    InFile {
        /// Zero-based index of its page in the opened file.
        page: u32,
        /// Its place there, see [`Existing::index`](blatt_pdf::Existing::index).
        index: u32,
    },
    /// One that the user has made.
    New(u32),
}

/// An annotation that the user has made.
#[derive(Debug, Clone, PartialEq)]
pub struct NewAnnotation {
    /// Zero-based index of its page in the opened file.
    pub page: u32,
    pub annotation: Annotation,
}

/// The annotations that differ from those in the opened file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Annotations {
    /// By number, in the order in which they are drawn.
    new: BTreeMap<u32, NewAnnotation>,
    /// By page and index.
    revised: BTreeMap<(u32, u32), Revised>,
}

impl Annotations {
    /// Returns those that the user has made, in the order in which they are drawn.
    pub fn added(&self) -> impl Iterator<Item = (AnnotationId, &NewAnnotation)> {
        let new = self.new.iter();
        new.map(|(number, new)| (AnnotationId::New(*number), new))
    }

    /// Returns an annotation that the user has made.
    pub fn get_added(&self, number: u32) -> Option<&NewAnnotation> {
        self.new.get(&number)
    }

    /// Returns what has become of annotations of the opened file, with page and index.
    pub fn revised(&self) -> impl Iterator<Item = (u32, u32, &Revised)> {
        let revised = self.revised.iter();
        revised.map(|((page, index), revised)| (*page, *index, revised))
    }

    /// Returns what has become of an annotation of the opened file, or `None` if it is as it was.
    pub fn revision(&self, page: u32, index: u32) -> Option<&Revised> {
        self.revised.get(&(page, index))
    }

    /// Returns whether all are as the opened file has them.
    pub fn is_empty(&self) -> bool {
        self.new.is_empty() && self.revised.is_empty()
    }

    /// Returns the number that the next annotation gets, and those after it the ones that follow.
    pub fn next_number(&self) -> u32 {
        self.new.last_key_value().map_or(0, |(last, _)| last + 1)
    }

    /// Returns the pages of the opened file whose annotations are others in `other`.
    pub fn changed_pages(&self, other: &Self) -> BTreeSet<u32> {
        let mut pages = BTreeSet::new();
        for (a, b) in [(self, other), (other, self)] {
            let new = a.new.iter();
            let new = new.filter(|(number, new)| b.new.get(number) != Some(new));
            pages.extend(new.map(|(_, new)| new.page));
            let revised = a.revised.iter();
            let revised = revised.filter(|(place, revised)| b.revised.get(place) != Some(revised));
            pages.extend(revised.map(|((page, _), _)| *page));
        }
        pages
    }

    /// Sets what becomes of an annotation of the opened file, and returns what it was until now.
    fn revise(&mut self, page: u32, index: u32, revised: Option<Revised>) -> Option<Revised> {
        match revised {
            Some(revised) => self.revised.insert((page, index), revised),
            None => self.revised.remove(&(page, index)),
        }
    }
}

/// Puts annotations on pages, all of them in one step.
#[derive(Debug)]
pub struct AddAnnotations {
    new: Vec<NewAnnotation>,
    /// The number of the first one; the others follow.
    first: u32,
    /// Where the first one is in the document, and on how many pages they are.
    place: Place,
}

/// Where annotations are, for the change log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Place {
    /// Zero-based index of the first page in the current order.
    page: usize,
    pages: usize,
}

impl Place {
    fn find(state: &State, sources: impl IntoIterator<Item = u32>) -> Self {
        let sources: BTreeSet<u32> = sources.into_iter().collect();
        let mut pages = state.pages.iter();
        Self {
            page: pages.position(|p| sources.contains(&p.source)).unwrap_or(0),
            pages: sources.len(),
        }
    }

    fn text(self) -> String {
        match self.pages {
            1 => format!("on page {}", self.page + 1),
            pages => format!("on {pages} pages"),
        }
    }
}

impl AddAnnotations {
    /// Creates a command that puts annotations on pages of the opened file.
    ///
    /// Those for pages that the document does not have any more are left out.
    pub fn new(new: impl IntoIterator<Item = NewAnnotation>) -> Self {
        Self {
            new: new.into_iter().collect(),
            first: 0,
            place: Place::default(),
        }
    }

    /// Returns the name of the command, and what it has done.
    fn words(&self) -> (&'static str, &'static str) {
        match self.new.first().map(|new| &new.annotation) {
            Some(Annotation::Note(_)) => ("Add note", "Added a note"),
            Some(Annotation::Markup(markup)) => match markup.kind {
                MarkupKind::Highlight => ("Highlight text", "Highlighted text"),
                MarkupKind::StrikeOut => ("Strike out text", "Struck out text"),
                MarkupKind::Underline | MarkupKind::Squiggly => {
                    ("Underline text", "Underlined text")
                }
            },
            _ => ("Add annotation", "Added an annotation"),
        }
    }
}

impl Command<State> for AddAnnotations {
    fn label(&self) -> &str {
        self.words().0
    }
    fn apply(&mut self, state: &mut State) -> bool {
        let sources: BTreeSet<u32> = state.pages.iter().map(|page| page.source).collect();
        self.new.retain(|new| sources.contains(&new.page));
        if self.new.is_empty() {
            return false;
        }
        self.first = state.annotations.next_number();
        self.place = Place::find(state, self.new.iter().map(|new| new.page));
        let numbered = (self.first..).zip(self.new.iter().cloned());
        state.annotations.new.extend(numbered);
        true
    }
    fn revert(&mut self, state: &mut State) {
        state.annotations.new.split_off(&self.first);
    }
    fn record(&self) -> Change {
        let label = format!("{} {}", self.words().1, self.place.text());
        Change::new("core.annotation.add", label)
    }
}

/// What has been there before a command has changed it.
#[derive(Debug, Clone)]
enum Before {
    InFile(u32, u32, Option<Revised>),
    New(u32, NewAnnotation),
}

impl Before {
    fn page(&self) -> u32 {
        match self {
            Self::InFile(page, ..) => *page,
            Self::New(_, new) => new.page,
        }
    }

    fn put_back(all: &[Self], state: &mut State) {
        for before in all.iter().rev() {
            match before {
                Self::InFile(page, index, revised) => {
                    state.annotations.revise(*page, *index, revised.clone());
                }
                Self::New(number, new) => {
                    state.annotations.new.insert(*number, new.clone());
                }
            }
        }
    }
}

/// Changes annotations, all of them in one step: their colors, what they say, or where notes are.
#[derive(Debug)]
pub struct EditAnnotations {
    edits: Vec<(AnnotationId, Edit)>,
    before: Vec<Before>,
    place: Place,
}

impl EditAnnotations {
    /// Creates a command that edits each of these annotations. Whatever is not in its edit stays.
    pub fn new(edits: impl IntoIterator<Item = (AnnotationId, Edit)>) -> Self {
        Self {
            edits: edits.into_iter().collect(),
            before: Vec::new(),
            place: Place::default(),
        }
    }

    /// Creates a command that gives each of these annotations its color: red, green and blue.
    pub fn recolor(colors: impl IntoIterator<Item = (AnnotationId, [u8; 3])>) -> Self {
        let colors = colors.into_iter();
        Self::new(colors.map(|(id, color)| (id, Edit::recolored(color))))
    }

    /// Returns what all of the edits are about, as far as one word can tell.
    fn about(&self) -> About {
        let edits = || self.edits.iter().map(|(_, edit)| edit);
        if edits().any(|edit| edit.text.is_some()) {
            About::Text
        } else if edits().any(|edit| edit.place.is_some()) {
            About::Place
        } else {
            About::Color
        }
    }
}

/// What an edit changes.
enum About {
    Color,
    Text,
    Place,
}

impl Command<State> for EditAnnotations {
    fn label(&self) -> &str {
        match self.about() {
            About::Color => "Change color",
            About::Text => "Change text",
            About::Place => "Move note",
        }
    }
    fn apply(&mut self, state: &mut State) -> bool {
        self.before.clear();
        for (id, edit) in &self.edits {
            let annotations = &mut state.annotations;
            self.before.extend(match *id {
                AnnotationId::New(number) => annotations.new.get_mut(&number).and_then(|new| {
                    let before = new.clone();
                    new.annotation = before.annotation.edited(edit);
                    (*new != before).then_some(Before::New(number, before))
                }),
                AnnotationId::InFile { page, index } => {
                    let before = annotations.revision(page, index).cloned();
                    let after = match &before {
                        Some(Revised::Deleted) => None,
                        Some(Revised::Edited(earlier)) => Some(earlier.then(edit)),
                        _ => Some(edit.clone()),
                    };
                    let after = after.map(Revised::Edited);
                    (after.is_some() && after != before).then(|| {
                        annotations.revise(page, index, after);
                        Before::InFile(page, index, before)
                    })
                }
            });
        }
        self.place = Place::find(state, self.before.iter().map(Before::page));
        !self.before.is_empty()
    }
    fn revert(&mut self, state: &mut State) {
        Before::put_back(&self.before, state);
    }
    fn record(&self) -> Change {
        let (op, what) = match (self.about(), self.before.len()) {
            (About::Color, 1) => ("recolor", "Changed the color of an annotation".into()),
            (About::Color, count) => {
                let what = format!("Changed the color of {count} annotations");
                ("recolor", what)
            }
            (About::Text, 1) => ("rewrite", "Changed what an annotation says".into()),
            (About::Text, count) => {
                let what = format!("Changed what {count} annotations say");
                ("rewrite", what)
            }
            (About::Place, 1) => ("move", "Moved a note".into()),
            (About::Place, count) => ("move", format!("Moved {count} notes")),
        };
        let label = format!("{what} {}", self.place.text());
        Change::new(format!("core.annotation.{op}"), label)
    }
}

/// Removes annotations, all of them in one step.
///
/// Those that the opened file has go with everything that belongs to them, such as comments.
#[derive(Debug)]
pub struct DeleteAnnotations {
    ids: Vec<AnnotationId>,
    before: Vec<Before>,
    place: Place,
}

impl DeleteAnnotations {
    /// Creates a command that removes these annotations.
    pub fn new(ids: impl IntoIterator<Item = AnnotationId>) -> Self {
        Self {
            ids: ids.into_iter().collect(),
            before: Vec::new(),
            place: Place::default(),
        }
    }
}

impl Command<State> for DeleteAnnotations {
    fn label(&self) -> &str {
        match self.ids[..] {
            [_] => "Delete annotation",
            _ => "Delete annotations",
        }
    }
    fn apply(&mut self, state: &mut State) -> bool {
        self.before.clear();
        for &id in &self.ids {
            let annotations = &mut state.annotations;
            self.before.extend(match id {
                AnnotationId::New(number) => {
                    let removed = annotations.new.remove(&number);
                    removed.map(|new| Before::New(number, new))
                }
                AnnotationId::InFile { page, index } => {
                    let before = annotations.revise(page, index, Some(Revised::Deleted));
                    let has_effect = before != Some(Revised::Deleted);
                    has_effect.then_some(Before::InFile(page, index, before))
                }
            });
        }
        self.place = Place::find(state, self.before.iter().map(Before::page));
        !self.before.is_empty()
    }
    fn revert(&mut self, state: &mut State) {
        Before::put_back(&self.before, state);
    }
    fn record(&self) -> Change {
        let what = match self.before.len() {
            1 => "an annotation".into(),
            count => format!("{count} annotations"),
        };
        let label = format!("Deleted {what} {}", self.place.text());
        Change::new("core.annotation.delete", label)
    }
}

#[cfg(test)]
mod tests {
    use blatt_pdf::{Markup, Note, Quad};

    use super::*;
    use crate::{DeletePages, History, MovePages, Pages};

    const YELLOW: [u8; 3] = [255, 230, 51];
    const GREEN: [u8; 3] = [140, 235, 140];
    const IN_FILE: AnnotationId = AnnotationId::InFile { page: 2, index: 5 };

    fn history() -> History<State> {
        History::new(State::new(Pages::from_count(4)))
    }

    fn marking(page: u32, kind: MarkupKind) -> NewAnnotation {
        let areas = [Quad::upright(1.0, 2.0, 30.0, 12.0)];
        NewAnnotation {
            page,
            annotation: Annotation::Markup(Markup::new(kind, areas, YELLOW)),
        }
    }

    fn add(pages: &[u32]) -> Box<AddAnnotations> {
        let new = pages
            .iter()
            .map(|page| marking(*page, MarkupKind::Highlight));
        Box::new(AddAnnotations::new(new))
    }

    fn colors(h: &History<State>) -> Vec<(u32, u32, [u8; 3])> {
        let new = h.state().annotations.added();
        let new = new.map(|(id, new)| match (id, &new.annotation) {
            (AnnotationId::New(number), Annotation::Markup(m)) => (number, new.page, m.color),
            other => panic!("{other:?}"),
        });
        new.collect()
    }

    #[test]
    fn markings_on_several_pages_are_one_step() {
        let mut h = history();
        assert!(h.execute(add(&[1, 2, 3])));
        assert_eq!(colors(&h), [(0, 1, YELLOW), (1, 2, YELLOW), (2, 3, YELLOW)]);
        assert_eq!(h.undo_label(), Some("Highlight text"));
        assert!(h.undo());
        assert_eq!(*h.state(), State::new(Pages::from_count(4)));
        assert!(h.redo());
        assert_eq!(colors(&h).len(), 3);
        // Those of pages that are not there are left out.
        assert!(!h.execute(add(&[9])));
        assert!(!h.execute(add(&[])));
    }

    #[test]
    fn markings_go_along_with_their_pages() {
        let mut h = history();
        h.execute(add(&[1]));
        h.execute(Box::new(MovePages::new([1], 4)));
        h.execute(Box::new(DeletePages::new([3])));
        // The page is gone, and nothing can be marked on it.
        assert_eq!(h.state().pages.len(), 3);
        assert!(!h.execute(add(&[1])));
        h.undo();
        assert_eq!(h.state().pages.get(3).unwrap().source, 1);
        assert_eq!(colors(&h), [(0, 1, YELLOW)]);
    }

    #[test]
    fn colors_change_and_come_back() {
        let mut h = history();
        h.execute(add(&[0, 1]));
        let recolor = |color| {
            let colors = [(AnnotationId::New(1), color), (IN_FILE, color)];
            Box::new(EditAnnotations::recolor(colors))
        };
        assert!(h.execute(recolor(GREEN)));
        assert_eq!(colors(&h), [(0, 0, YELLOW), (1, 1, GREEN)]);
        let revised = |h: &History<State>| h.state().annotations.revision(2, 5).cloned();
        let green = Some(Revised::Edited(Edit::recolored(GREEN)));
        assert_eq!(revised(&h), green);
        assert!(!h.execute(recolor(GREEN)), "it is so already");
        h.undo();
        assert_eq!((colors(&h)[1].2, revised(&h)), (YELLOW, None));
        h.redo();
        h.execute(recolor([1, 2, 3]));
        h.undo();
        assert_eq!(revised(&h), green);
        // Nothing gives a color to what is gone.
        h.execute(Box::new(DeleteAnnotations::new([
            AnnotationId::New(1),
            IN_FILE,
        ])));
        assert!(!h.execute(recolor([1, 2, 3])));
        assert_eq!(revised(&h), Some(Revised::Deleted));
    }

    #[test]
    fn deleted_markings_come_back_in_their_order() {
        let mut h = history();
        h.execute(add(&[0, 0, 0]));
        let delete = || Box::new(DeleteAnnotations::new([AnnotationId::New(1), IN_FILE]));
        assert!(h.execute(delete()));
        assert!(!h.execute(delete()));
        assert_eq!(h.undo_label(), Some("Delete annotations"));
        let numbers: Vec<u32> = colors(&h).iter().map(|(number, ..)| *number).collect();
        assert_eq!(numbers, [0, 2]);
        h.undo();
        assert_eq!(colors(&h).len(), 3);
        assert!(h.state().annotations.revised().next().is_none());
        // The number of the last one is free again once it is gone.
        h.execute(Box::new(DeleteAnnotations::new([AnnotationId::New(2)])));
        h.execute(add(&[3]));
        assert_eq!(colors(&h)[2], (2, 3, YELLOW));
        h.undo();
        h.undo();
        assert_eq!(colors(&h)[2], (2, 0, YELLOW));
    }

    #[test]
    fn only_pages_with_other_annotations_have_changed() {
        let mut h = history();
        h.execute(add(&[0, 1]));
        let before = h.state().annotations.clone();
        assert!(before.changed_pages(&before).is_empty());
        h.execute(Box::new(EditAnnotations::recolor([(IN_FILE, GREEN)])));
        h.execute(Box::new(DeleteAnnotations::new([AnnotationId::New(1)])));
        let after = &h.state().annotations;
        for pages in [before.changed_pages(after), after.changed_pages(&before)] {
            assert_eq!(pages.into_iter().collect::<Vec<_>>(), [1, 2]);
        }
    }

    #[test]
    fn records_describe_the_change() {
        let mut h = history();
        h.execute(Box::new(MovePages::new([0], 4)));
        h.execute(add(&[2]));
        let lines = [1, 3].map(|page| marking(page, MarkupKind::StrikeOut));
        h.execute(Box::new(AddAnnotations::new(lines)));
        h.execute(Box::new(EditAnnotations::recolor([(IN_FILE, GREEN)])));
        h.execute(Box::new(DeleteAnnotations::new([
            AnnotationId::New(0),
            IN_FILE,
        ])));
        let labels: Vec<String> = h.pending_changes().into_iter().map(|c| c.label).collect();
        assert_eq!(
            labels[1..],
            [
                "Highlighted text on page 2",
                "Struck out text on 2 pages",
                "Changed the color of an annotation on page 2",
                "Deleted 2 annotations on page 2",
            ]
        );
    }

    fn note(page: u32, text: &str) -> NewAnnotation {
        NewAnnotation {
            page,
            annotation: Annotation::Note(Note::new([5.0, 6.0], YELLOW, text)),
        }
    }

    #[test]
    fn each_edit_of_a_note_is_a_step_of_its_own() {
        let mut h = history();
        h.execute(Box::new(AddAnnotations::new([note(1, "First")])));
        assert_eq!(h.undo_label(), Some("Add note"));
        let edit = |edit: &Edit| {
            let edits = [
                (AnnotationId::New(0), edit.clone()),
                (IN_FILE, edit.clone()),
            ];
            Box::new(EditAnnotations::new(edits))
        };
        let (text, place) = (Edit::rewritten("Second"), Edit::moved([50.0, 60.0]));
        for (one, label) in [(&text, "Change text"), (&place, "Move note")] {
            assert!(h.execute(edit(one)) && !h.execute(edit(one)), "{label}");
            assert_eq!(h.undo_label(), Some(label));
        }
        let now = |h: &History<State>| {
            let annotations = &h.state().annotations;
            let new = annotations.get_added(0).unwrap().annotation.clone();
            (new, annotations.revision(2, 5).cloned())
        };
        let moved = Annotation::Note(Note::new([50.0, 60.0], YELLOW, "Second"));
        assert_eq!(now(&h), (moved, Some(Revised::Edited(text.then(&place)))));
        h.undo();
        let rewritten = note(1, "Second").annotation;
        assert_eq!(now(&h), (rewritten, Some(Revised::Edited(text))));
        h.undo();
        assert_eq!(now(&h), (note(1, "First").annotation, None));
        h.redo();
        h.redo();
        h.execute(Box::new(EditAnnotations::recolor([(IN_FILE, GREEN)])));
        let labels: Vec<String> = h.pending_changes().into_iter().map(|c| c.label).collect();
        let expected = [
            "Added a note on page 2",
            "Changed what 2 annotations say on 2 pages",
            "Moved 2 notes on 2 pages",
            "Changed the color of an annotation on page 3",
        ];
        assert_eq!(labels, expected);
    }
}
