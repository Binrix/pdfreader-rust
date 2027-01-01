use crate::{Change, Command};

/// Clockwise page rotation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    /// Returns the rotation by this many quarter turns clockwise, of which four are none.
    pub fn from_quarters(quarters: u8) -> Self {
        match quarters % 4 {
            0 => Self::R0,
            1 => Self::R90,
            2 => Self::R180,
            _ => Self::R270,
        }
    }

    /// Returns the number of quarter turns clockwise, from 0 to 3.
    pub fn quarters(self) -> u8 {
        self as u8
    }

    /// Returns this rotation followed by another one.
    pub fn then(self, next: Self) -> Self {
        Self::from_quarters(self.quarters() + next.quarters())
    }

    /// Returns the rotation that takes this one back.
    pub fn inverse(self) -> Self {
        Self::from_quarters(4 - self.quarters())
    }

    /// Returns the rotation in degrees.
    pub fn degrees(self) -> u16 {
        90 * u16::from(self.quarters())
    }
}

/// A page in the current order, pointing back to its page in the opened file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRef {
    /// Zero-based page index in the opened file.
    pub source: u32,
    pub rotation: Rotation,
}

/// Order and rotation of all pages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pages(Vec<PageRef>);

impl Pages {
    /// Creates `n` unrotated pages in their original order.
    pub fn from_count(n: u32) -> Self {
        Self(
            (0..n)
                .map(|source| PageRef {
                    source,
                    rotation: Rotation::R0,
                })
                .collect(),
        )
    }

    /// Returns the number of pages.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if there are no pages.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the page at `index`, or `None` if out of range.
    pub fn get(&self, index: usize) -> Option<&PageRef> {
        self.0.get(index)
    }

    /// Returns an iterator over the pages in their current order.
    pub fn iter(&self) -> impl Iterator<Item = &PageRef> {
        self.0.iter()
    }

    /// Removes the pages at `indices`, which are ascending and exist, and returns them.
    fn take(&mut self, indices: &[usize]) -> Vec<PageRef> {
        let mut taken = Vec::with_capacity(indices.len());
        let mut index = 0;
        self.0.retain(|page| {
            let is_taken = indices.get(taken.len()) == Some(&index);
            if is_taken {
                taken.push(*page);
            }
            index += 1;
            !is_taken
        });
        taken
    }

    /// Undoes [`take`](Self::take): `pages` are at `indices` afterwards.
    fn put_back(&mut self, indices: &[usize], pages: &[PageRef]) {
        let mut others = std::mem::take(&mut self.0).into_iter();
        let mut all = Vec::with_capacity(others.len() + pages.len());
        for (&index, page) in indices.iter().zip(pages) {
            all.extend(others.by_ref().take(index - all.len()));
            all.push(*page);
        }
        all.extend(others);
        self.0 = all;
    }
}

// So that the commands for pages work on them alone as well as on a whole document.
impl AsMut<Self> for Pages {
    fn as_mut(&mut self) -> &mut Self {
        self
    }
}

/// Rotates pages, all of them by the same angle.
#[derive(Debug)]
pub struct RotatePages {
    indices: Vec<usize>,
    by: Rotation,
}

impl RotatePages {
    /// Creates a command that rotates the pages at `indices` clockwise by `by`.
    ///
    /// Indices past the last page are left out, and naming a page twice rotates it once.
    pub fn new(indices: impl IntoIterator<Item = usize>, by: Rotation) -> Self {
        Self {
            indices: ascending(indices),
            by,
        }
    }

    fn rotate(&self, pages: &mut Pages, by: Rotation) {
        for &index in &self.indices {
            if let Some(page) = pages.0.get_mut(index) {
                page.rotation = page.rotation.then(by);
            }
        }
    }
}

impl<S: AsMut<Pages>> Command<S> for RotatePages {
    fn label(&self) -> &str {
        match self.indices[..] {
            [_] => "Rotate page",
            _ => "Rotate pages",
        }
    }
    fn apply(&mut self, state: &mut S) -> bool {
        let pages = state.as_mut();
        self.indices.retain(|&index| index < pages.len());
        if self.indices.is_empty() || self.by == Rotation::R0 {
            return false;
        }
        self.rotate(pages, self.by);
        true
    }
    fn revert(&mut self, state: &mut S) {
        self.rotate(state.as_mut(), self.by.inverse());
    }
    fn record(&self) -> Change {
        let pages = match self.indices[..] {
            [index] => format!("page {}", index + 1),
            _ => format!("{} pages", self.indices.len()),
        };
        let degrees = self.by.degrees();
        Change::new("core.page.rotate", format!("Rotated {pages} by {degrees}°"))
    }
}

/// Removes pages.
///
/// Has no effect if none would be left: a PDF without pages is invalid.
#[derive(Debug)]
pub struct DeletePages {
    indices: Vec<usize>,
    /// The pages that were there, in the same order.
    removed: Vec<PageRef>,
}

impl DeletePages {
    /// Creates a command that removes the pages at `indices`.
    ///
    /// Indices past the last page are left out, and a page can be named twice.
    pub fn new(indices: impl IntoIterator<Item = usize>) -> Self {
        Self {
            indices: ascending(indices),
            removed: Vec::new(),
        }
    }
}

impl<S: AsMut<Pages>> Command<S> for DeletePages {
    fn label(&self) -> &str {
        match self.indices[..] {
            [_] => "Delete page",
            _ => "Delete pages",
        }
    }
    fn apply(&mut self, state: &mut S) -> bool {
        let pages = state.as_mut();
        self.indices.retain(|&index| index < pages.len());
        if self.indices.is_empty() || self.indices.len() == pages.len() {
            return false;
        }
        self.removed = pages.take(&self.indices);
        true
    }
    fn revert(&mut self, state: &mut S) {
        state.as_mut().put_back(&self.indices, &self.removed);
    }
    fn record(&self) -> Change {
        let label = match self.indices[..] {
            [index] => format!("Deleted page {}", index + 1),
            _ => format!("Deleted {} pages", self.indices.len()),
        };
        Change::new("core.page.delete", label)
    }
}

/// Moves pages to another place, where they follow each other in the order they have had.
#[derive(Debug)]
pub struct MovePages {
    indices: Vec<usize>,
    before: usize,
}

impl MovePages {
    /// Creates a command that moves the pages at `indices` in front of the page that is at index
    /// `before` until then, or behind the last one if there is none.
    ///
    /// Indices past the last page are left out, and a page can be named twice.
    pub fn new(indices: impl IntoIterator<Item = usize>, before: usize) -> Self {
        Self {
            indices: ascending(indices),
            before,
        }
    }

    /// Returns whether the pages are not where they are to go already.
    pub fn has_effect(&self) -> bool {
        // Without a gap between them, they can be.
        let start = self.start();
        let are_there = self.indices.iter().copied();
        !are_there.eq(start..start + self.indices.len())
    }

    /// Returns the index of the first of these pages after the move.
    fn start(&self) -> usize {
        self.before - self.indices.partition_point(|&index| index < self.before)
    }
}

impl<S: AsMut<Pages>> Command<S> for MovePages {
    fn label(&self) -> &str {
        match self.indices[..] {
            [_] => "Move page",
            _ => "Move pages",
        }
    }
    fn apply(&mut self, state: &mut S) -> bool {
        let pages = state.as_mut();
        self.indices.retain(|&index| index < pages.len());
        self.before = self.before.min(pages.len());
        if !self.has_effect() {
            return false;
        }
        let start = self.start();
        let moved = pages.take(&self.indices);
        pages.0.splice(start..start, moved);
        true
    }
    fn revert(&mut self, state: &mut S) {
        let pages = state.as_mut();
        let start = self.start();
        let moved: Vec<PageRef> = pages.0.drain(start..start + self.indices.len()).collect();
        pages.put_back(&self.indices, &moved);
    }
    fn record(&self) -> Change {
        let to = self.start() + 1;
        let label = match self.indices[..] {
            [index] => format!("Moved page {} to position {to}", index + 1),
            _ => format!("Moved {} pages to position {to}", self.indices.len()),
        };
        Change::new("core.page.move", label)
    }
}

/// Returns the indices in ascending order and each of them once.
fn ascending(indices: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut indices: Vec<usize> = indices.into_iter().collect();
    indices.sort_unstable();
    indices.dedup();
    indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;

    fn sources(p: &Pages) -> Vec<u32> {
        p.iter().map(|r| r.source).collect()
    }

    #[test]
    fn rotations_add_up() {
        use Rotation::*;
        assert_eq!((R90.then(R180), R270.then(R180)), (R270, R90));
        for rotation in [R0, R90, R180, R270] {
            assert_eq!(rotation.then(rotation.inverse()), R0);
            assert_eq!(Rotation::from_quarters(rotation.quarters() + 4), rotation);
            assert_eq!(rotation.degrees(), u16::from(rotation.quarters()) * 90);
        }
    }

    #[test]
    fn many_pages_rotate_in_one_step() {
        let mut h = History::new(Pages::from_count(4));
        h.execute(Box::new(RotatePages::new([1], Rotation::R90)));
        // One of them twice, and one that does not exist.
        h.execute(Box::new(RotatePages::new([3, 1, 3, 9], Rotation::R270)));
        let degrees = |h: &History<Pages>| -> Vec<u16> {
            h.state().iter().map(|p| p.rotation.degrees()).collect()
        };
        assert_eq!(degrees(&h), [0, 0, 0, 270]);
        assert_eq!(h.undo_label(), Some("Rotate pages"));
        h.undo();
        assert_eq!(degrees(&h), [0, 90, 0, 0]);
        h.redo();
        assert_eq!(degrees(&h), [0, 0, 0, 270]);
        let labels: Vec<String> = h.pending_changes().into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Rotated page 2 by 90°", "Rotated 2 pages by 270°"]);
    }

    #[test]
    fn rotate_and_undo() {
        let mut h = History::new(Pages::from_count(3));
        h.execute(Box::new(RotatePages::new([1], Rotation::R90)));
        assert_eq!(h.state().get(1).unwrap().rotation.degrees(), 90);
        h.undo();
        assert_eq!(*h.state(), Pages::from_count(3));
    }

    #[test]
    fn delete_and_undo_restores_order() {
        let mut h = History::new(Pages::from_count(4));
        h.execute(Box::new(DeletePages::new([1])));
        assert_eq!(sources(h.state()), [0, 2, 3]);
        assert_eq!(h.undo_label(), Some("Delete page"));
        h.undo();
        assert_eq!(sources(h.state()), [0, 1, 2, 3]);
        h.redo();
        assert_eq!(sources(h.state()), [0, 2, 3]);
        // Several at once, one of them twice, and one that does not exist.
        h.undo();
        h.execute(Box::new(DeletePages::new([3, 0, 3, 7])));
        assert_eq!(sources(h.state()), [1, 2]);
        assert_eq!(h.undo_label(), Some("Delete pages"));
        h.undo();
        assert_eq!(*h.state(), Pages::from_count(4));
    }

    #[test]
    fn last_page_survives() {
        let mut h = History::new(Pages::from_count(1));
        assert!(!h.execute(Box::new(DeletePages::new([0]))));
        assert_eq!(h.state().len(), 1);
        assert!(!h.can_undo());
        let mut h = History::new(Pages::from_count(3));
        assert!(!h.execute(Box::new(DeletePages::new(0..3))));
        assert!(h.execute(Box::new(DeletePages::new(0..2))));
        assert_eq!(sources(h.state()), [2]);
    }

    #[test]
    fn move_and_undo() {
        let mut h = History::new(Pages::from_count(4));
        h.execute(Box::new(MovePages::new([0], 4)));
        assert_eq!(sources(h.state()), [1, 2, 3, 0]);
        h.undo();
        assert_eq!(sources(h.state()), [0, 1, 2, 3]);
        h.redo();
        assert_eq!(sources(h.state()), [1, 2, 3, 0]);
    }

    #[test]
    fn moved_pages_follow_each_other() {
        for (indices, before, expected) in [
            (&[1, 4][..], 3, [0, 2, 1, 4, 3, 5]),
            (&[1, 4], 0, [1, 4, 0, 2, 3, 5]),
            (&[1, 4], 6, [0, 2, 3, 5, 1, 4]),
            (&[4, 1, 4, 9], 99, [0, 2, 3, 5, 1, 4]),
            // The gap is beside one of them, or between them.
            (&[1, 4], 1, [0, 1, 4, 2, 3, 5]),
            (&[1, 4], 2, [0, 1, 4, 2, 3, 5]),
            (&[2, 3, 5], 3, [0, 1, 2, 3, 5, 4]),
        ] {
            let mut h = History::new(Pages::from_count(6));
            let command = MovePages::new(indices.iter().copied(), before);
            assert!(h.execute(Box::new(command)));
            assert_eq!(sources(h.state()), expected, "{indices:?} before {before}");
            h.undo();
            assert_eq!(*h.state(), Pages::from_count(6));
            h.redo();
            assert_eq!(sources(h.state()), expected);
        }
    }

    #[test]
    fn a_move_to_the_same_place_does_nothing() {
        let mut h = History::new(Pages::from_count(5));
        for (indices, before) in [
            (&[2][..], 2),
            (&[2], 3),
            (&[1, 2], 1),
            (&[1, 2], 2),
            (&[1, 2], 3),
            (&[4], 9),
            (&[0, 1, 2, 3, 4], 2),
            (&[], 2),
        ] {
            let command = MovePages::new(indices.iter().copied(), before);
            assert!(!h.execute(Box::new(command)), "{indices:?} before {before}");
        }
        assert!(!h.can_undo());
    }

    #[test]
    fn out_of_range_does_nothing() {
        let mut h = History::new(Pages::from_count(2));
        assert!(!h.execute(Box::new(MovePages::new([9], 0))));
        assert!(!h.execute(Box::new(RotatePages::new([9], Rotation::R90))));
        assert!(!h.execute(Box::new(RotatePages::new([0], Rotation::R0))));
        assert!(!h.execute(Box::new(DeletePages::new([9]))));
        assert!(!h.can_undo());
        assert_eq!(*h.state(), Pages::from_count(2));
    }

    #[test]
    fn nothing_is_redone_on_pages_that_are_not_the_same() {
        let mut h = History::new(Pages::from_count(4));
        h.execute(Box::new(MovePages::new([0], 4)));
        h.execute(Box::new(DeletePages::new([0])));
        assert_eq!(sources(h.state()), [2, 3, 0]);
        h.undo();
        // The move turns out to be impossible. Redone now, the deletion would hit page 1.
        h.withdraw();
        assert!(!h.redo() && !h.can_redo());
        assert_eq!(*h.state(), Pages::from_count(4));
    }

    #[test]
    fn records_describe_the_change() {
        let mut h = History::new(Pages::from_count(5));
        h.execute(Box::new(RotatePages::new([3], Rotation::R90)));
        h.execute(Box::new(DeletePages::new([0])));
        h.execute(Box::new(MovePages::new([0], 4)));
        h.execute(Box::new(MovePages::new([0, 1], 3)));
        h.execute(Box::new(DeletePages::new([0, 1])));
        let labels: Vec<String> = h.pending_changes().into_iter().map(|c| c.label).collect();
        assert_eq!(
            labels,
            [
                "Rotated page 4 by 90°",
                "Deleted page 1",
                "Moved page 1 to position 4",
                "Moved 2 pages to position 2",
                "Deleted 2 pages"
            ]
        );
    }
}
