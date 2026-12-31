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
        let mut indices: Vec<usize> = indices.into_iter().collect();
        indices.sort_unstable();
        indices.dedup();
        Self { indices, by }
    }

    fn rotate(&self, pages: &mut Pages, by: Rotation) {
        for &index in &self.indices {
            if let Some(page) = pages.0.get_mut(index) {
                page.rotation = page.rotation.then(by);
            }
        }
    }
}

impl Command<Pages> for RotatePages {
    fn label(&self) -> &str {
        match self.indices[..] {
            [_] => "Rotate page",
            _ => "Rotate pages",
        }
    }
    fn apply(&mut self, pages: &mut Pages) -> bool {
        self.indices.retain(|&index| index < pages.len());
        if self.indices.is_empty() || self.by == Rotation::R0 {
            return false;
        }
        self.rotate(pages, self.by);
        true
    }
    fn revert(&mut self, pages: &mut Pages) {
        self.rotate(pages, self.by.inverse());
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

/// Removes one page.
///
/// Has no effect on the last remaining page: a PDF without pages is invalid.
#[derive(Debug)]
pub struct DeletePage {
    index: usize,
    removed: Option<PageRef>,
}

impl DeletePage {
    /// Creates a command that removes the page at `index`.
    pub fn new(index: usize) -> Self {
        Self {
            index,
            removed: None,
        }
    }
}

impl Command<Pages> for DeletePage {
    fn label(&self) -> &str {
        "Delete page"
    }
    fn apply(&mut self, pages: &mut Pages) -> bool {
        if self.index >= pages.len() || pages.len() < 2 {
            return false;
        }
        self.removed = Some(pages.0.remove(self.index));
        true
    }
    fn revert(&mut self, pages: &mut Pages) {
        if let Some(p) = self.removed.take() {
            pages.0.insert(self.index, p);
        }
    }
    fn record(&self) -> Change {
        Change::new(
            "core.page.delete",
            format!("Deleted page {}", self.index + 1),
        )
    }
}

/// Moves one page to a new position.
#[derive(Debug)]
pub struct MovePage {
    from: usize,
    to: usize,
}

impl MovePage {
    /// Creates a command that moves the page at `from` so it ends up at index `to`.
    pub fn new(from: usize, to: usize) -> Self {
        Self { from, to }
    }
}

impl Command<Pages> for MovePage {
    fn label(&self) -> &str {
        "Move page"
    }
    fn apply(&mut self, pages: &mut Pages) -> bool {
        if self.from == self.to || self.from >= pages.len() || self.to >= pages.len() {
            return false;
        }
        let p = pages.0.remove(self.from);
        pages.0.insert(self.to, p);
        true
    }
    fn revert(&mut self, pages: &mut Pages) {
        let p = pages.0.remove(self.to);
        pages.0.insert(self.from, p);
    }
    fn record(&self) -> Change {
        Change::new(
            "core.page.move",
            format!("Moved page {} to position {}", self.from + 1, self.to + 1),
        )
    }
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
        h.execute(Box::new(DeletePage::new(1)));
        assert_eq!(sources(h.state()), [0, 2, 3]);
        h.undo();
        assert_eq!(sources(h.state()), [0, 1, 2, 3]);
        h.redo();
        assert_eq!(sources(h.state()), [0, 2, 3]);
    }

    #[test]
    fn last_page_survives() {
        let mut h = History::new(Pages::from_count(1));
        assert!(!h.execute(Box::new(DeletePage::new(0))));
        assert_eq!(h.state().len(), 1);
        assert!(!h.can_undo());
    }

    #[test]
    fn move_and_undo() {
        let mut h = History::new(Pages::from_count(4));
        h.execute(Box::new(MovePage::new(0, 3)));
        assert_eq!(sources(h.state()), [1, 2, 3, 0]);
        h.undo();
        assert_eq!(sources(h.state()), [0, 1, 2, 3]);
    }

    #[test]
    fn out_of_range_does_nothing() {
        let mut h = History::new(Pages::from_count(2));
        assert!(!h.execute(Box::new(MovePage::new(0, 9))));
        assert!(!h.execute(Box::new(MovePage::new(1, 1))));
        assert!(!h.execute(Box::new(RotatePages::new([9], Rotation::R90))));
        assert!(!h.execute(Box::new(RotatePages::new([0], Rotation::R0))));
        assert!(!h.execute(Box::new(DeletePage::new(9))));
        assert!(!h.can_undo());
        assert_eq!(*h.state(), Pages::from_count(2));
    }

    #[test]
    fn records_describe_the_change() {
        let mut h = History::new(Pages::from_count(5));
        h.execute(Box::new(RotatePages::new([3], Rotation::R90)));
        h.execute(Box::new(DeletePage::new(0)));
        let labels: Vec<String> = h.pending_changes().into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Rotated page 4 by 90°", "Deleted page 1"]);
    }
}
