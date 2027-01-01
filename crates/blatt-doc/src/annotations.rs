//! What the user has changed about the annotations of a document.
//!
//! They belong to the pages of the opened file, whatever becomes of these: a page that moves
//! takes them along, and one that is deleted and comes back still has them.

use std::collections::{BTreeMap, BTreeSet};

use blatt_pdf::{Annotation, MarkupKind, Revised};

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
    pub fn revised(&self) -> impl Iterator<Item = (u32, u32, Revised)> {
        let revised = self.revised.iter();
        revised.map(|((page, index), revised)| (*page, *index, *revised))
    }

    /// Returns what has become of an annotation of the opened file, or `None` if it is as it was.
    pub fn revision(&self, page: u32, index: u32) -> Option<Revised> {
        self.revised.get(&(page, index)).copied()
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

    fn kind(&self) -> Option<MarkupKind> {
        self.new.first().map(|new| match &new.annotation {
            Annotation::Markup(markup) => markup.kind,
            _ => MarkupKind::Highlight,
        })
    }
}

impl Command<State> for AddAnnotations {
    fn label(&self) -> &str {
        match self.kind() {
            Some(MarkupKind::Underline | MarkupKind::Squiggly) => "Underline text",
            Some(MarkupKind::StrikeOut) => "Strike out text",
            _ => "Highlight text",
        }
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
        let what = match self.kind() {
            Some(MarkupKind::Underline | MarkupKind::Squiggly) => "Underlined",
            Some(MarkupKind::StrikeOut) => "Struck out",
            _ => "Highlighted",
        };
        let label = format!("{what} text {}", self.place.text());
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
                    state.annotations.revise(*page, *index, *revised);
                }
                Self::New(number, new) => {
                    state.annotations.new.insert(*number, new.clone());
                }
            }
        }
    }
}

/// Gives annotations other colors, all of them in one step.
#[derive(Debug)]
pub struct RecolorAnnotations {
    colors: Vec<(AnnotationId, [u8; 3])>,
    before: Vec<Before>,
    place: Place,
}

impl RecolorAnnotations {
    /// Creates a command that gives each of these annotations its color: red, green and blue.
    pub fn new(colors: impl IntoIterator<Item = (AnnotationId, [u8; 3])>) -> Self {
        Self {
            colors: colors.into_iter().collect(),
            before: Vec::new(),
            place: Place::default(),
        }
    }
}

impl Command<State> for RecolorAnnotations {
    fn label(&self) -> &str {
        "Change color"
    }
    fn apply(&mut self, state: &mut State) -> bool {
        self.before.clear();
        for &(id, color) in &self.colors {
            let annotations = &mut state.annotations;
            self.before.extend(match id {
                AnnotationId::New(number) => annotations.new.get_mut(&number).and_then(|new| {
                    let before = new.clone();
                    new.annotation = before.annotation.in_color(color);
                    (*new != before).then_some(Before::New(number, before))
                }),
                AnnotationId::InFile { page, index } => {
                    let before = annotations.revision(page, index);
                    let after = Revised::Recolored(color);
                    let has_effect = before != Some(after) && before != Some(Revised::Deleted);
                    has_effect.then(|| {
                        annotations.revise(page, index, Some(after));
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
        let what = match self.before.len() {
            1 => "the color of a marking".into(),
            count => format!("the color of {count} markings"),
        };
        let label = format!("Changed {what} {}", self.place.text());
        Change::new("core.annotation.recolor", label)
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
            [_] => "Delete marking",
            _ => "Delete markings",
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
            1 => "a marking".into(),
            count => format!("{count} markings"),
        };
        let label = format!("Deleted {what} {}", self.place.text());
        Change::new("core.annotation.delete", label)
    }
}

#[cfg(test)]
mod tests {
    use blatt_pdf::{Markup, Quad};

    use super::*;
    use crate::{DeletePages, History, MovePages, Pages};

    const YELLOW: [u8; 3] = [255, 230, 51];
    const GREEN: [u8; 3] = [140, 235, 140];
    const IN_FILE: AnnotationId = AnnotationId::InFile { page: 2, index: 5 };

    fn history() -> History<State> {
        History::new(State::new(Pages::from_count(4)))
    }

    fn marking(page: u32, kind: MarkupKind) -> NewAnnotation {
        let areas = [Quad::upright(1.0, 2.0, 30.0, 12.0)].into();
        let color = YELLOW;
        NewAnnotation {
            page,
            annotation: Annotation::Markup(Markup { kind, areas, color }),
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
            Box::new(RecolorAnnotations::new(colors))
        };
        assert!(h.execute(recolor(GREEN)));
        assert_eq!(colors(&h), [(0, 0, YELLOW), (1, 1, GREEN)]);
        let revised = |h: &History<State>| h.state().annotations.revision(2, 5);
        assert_eq!(revised(&h), Some(Revised::Recolored(GREEN)));
        assert!(!h.execute(recolor(GREEN)), "it is so already");
        h.undo();
        assert_eq!((colors(&h)[1].2, revised(&h)), (YELLOW, None));
        h.redo();
        h.execute(recolor([1, 2, 3]));
        h.undo();
        assert_eq!(revised(&h), Some(Revised::Recolored(GREEN)));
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
        assert_eq!(h.undo_label(), Some("Delete markings"));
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
        h.execute(Box::new(RecolorAnnotations::new([(IN_FILE, GREEN)])));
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
        h.execute(Box::new(RecolorAnnotations::new([(IN_FILE, GREEN)])));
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
                "Changed the color of a marking on page 2",
                "Deleted 2 markings on page 2",
            ]
        );
    }
}
