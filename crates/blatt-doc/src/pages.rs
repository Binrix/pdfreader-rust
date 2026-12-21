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
    /// Returns the rotation turned a further 90° clockwise.
    pub fn clockwise(self) -> Self {
        match self {
            Self::R0 => Self::R90,
            Self::R90 => Self::R180,
            Self::R180 => Self::R270,
            Self::R270 => Self::R0,
        }
    }

    /// Returns the rotation turned 90° counter-clockwise.
    pub fn counter_clockwise(self) -> Self {
        match self {
            Self::R0 => Self::R270,
            Self::R90 => Self::R0,
            Self::R180 => Self::R90,
            Self::R270 => Self::R180,
        }
    }

    /// Returns the rotation in degrees.
    pub fn degrees(self) -> u16 {
        match self {
            Self::R0 => 0,
            Self::R90 => 90,
            Self::R180 => 180,
            Self::R270 => 270,
        }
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

/// Rotates one page by 90° clockwise.
#[derive(Debug)]
pub struct RotatePage {
    index: usize,
}

impl RotatePage {
    /// Creates a command that rotates the page at `index`.
    pub fn new(index: usize) -> Self {
        Self { index }
    }
}

impl Command<Pages> for RotatePage {
    fn label(&self) -> &str {
        "Rotate page"
    }
    fn apply(&mut self, pages: &mut Pages) -> bool {
        let Some(p) = pages.0.get_mut(self.index) else {
            return false;
        };
        p.rotation = p.rotation.clockwise();
        true
    }
    fn revert(&mut self, pages: &mut Pages) {
        if let Some(p) = pages.0.get_mut(self.index) {
            p.rotation = p.rotation.counter_clockwise();
        }
    }
    fn record(&self) -> Change {
        Change::new(
            "core.page.rotate",
            format!("Rotated page {} by 90°", self.index + 1),
        )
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
    fn rotate_four_times_is_identity() {
        let mut r = Rotation::R0;
        for _ in 0..4 {
            r = r.clockwise();
        }
        assert_eq!(r, Rotation::R0);
        assert_eq!(Rotation::R90.counter_clockwise(), Rotation::R0);
    }

    #[test]
    fn rotate_and_undo() {
        let (mut h, mut p) = (History::new(), Pages::from_count(3));
        h.execute(Box::new(RotatePage::new(1)), &mut p);
        assert_eq!(p.get(1).unwrap().rotation.degrees(), 90);
        h.undo(&mut p);
        assert_eq!(p, Pages::from_count(3));
    }

    #[test]
    fn delete_and_undo_restores_order() {
        let (mut h, mut p) = (History::new(), Pages::from_count(4));
        h.execute(Box::new(DeletePage::new(1)), &mut p);
        assert_eq!(sources(&p), [0, 2, 3]);
        h.undo(&mut p);
        assert_eq!(sources(&p), [0, 1, 2, 3]);
        h.redo(&mut p);
        assert_eq!(sources(&p), [0, 2, 3]);
    }

    #[test]
    fn last_page_survives() {
        let (mut h, mut p) = (History::new(), Pages::from_count(1));
        assert!(!h.execute(Box::new(DeletePage::new(0)), &mut p));
        assert_eq!(p.len(), 1);
        assert!(!h.can_undo());
    }

    #[test]
    fn move_and_undo() {
        let (mut h, mut p) = (History::new(), Pages::from_count(4));
        h.execute(Box::new(MovePage::new(0, 3)), &mut p);
        assert_eq!(sources(&p), [1, 2, 3, 0]);
        h.undo(&mut p);
        assert_eq!(sources(&p), [0, 1, 2, 3]);
    }

    #[test]
    fn out_of_range_does_nothing() {
        let (mut h, mut p) = (History::new(), Pages::from_count(2));
        assert!(!h.execute(Box::new(MovePage::new(0, 9)), &mut p));
        assert!(!h.execute(Box::new(MovePage::new(1, 1)), &mut p));
        assert!(!h.execute(Box::new(RotatePage::new(9)), &mut p));
        assert!(!h.execute(Box::new(DeletePage::new(9)), &mut p));
        assert!(!h.can_undo());
        assert_eq!(p, Pages::from_count(2));
    }

    #[test]
    fn records_describe_the_change() {
        let (mut h, mut p) = (History::new(), Pages::from_count(5));
        h.execute(Box::new(RotatePage::new(3)), &mut p);
        h.execute(Box::new(DeletePage::new(0)), &mut p);
        let labels: Vec<String> = h.pending_changes().into_iter().map(|c| c.label).collect();
        assert_eq!(labels, ["Rotated page 4 by 90°", "Deleted page 1"]);
    }
}
