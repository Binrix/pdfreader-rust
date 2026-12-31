//! The outline as a flat list of rows, with branches to open and close.
//!
//! An entry that leads to a deleted page is left out, and the entries below it take its place.
//! `blatt-pdf` does the same when it saves the document.

use blatt_text::{Destination, OutlineItem, Target};

/// Where an entry leads in the opened file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub page: u32,
    /// The point that belongs in the top-left corner of the view, in points
    /// on the page. `None` means the top of the page.
    pub at: Option<(f32, f32)>,
}

impl Place {
    /// Returns where a destination is, or `None` if the document has no such page.
    pub fn new(dest: &Destination, page_count: usize) -> Option<Self> {
        (dest.page < page_count).then_some(Self {
            page: dest.page as u32,
            at: dest.at.map(|p| (p.x, p.y)),
        })
    }
}

/// One entry of the outline.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub title: String,
    /// 0 for the top level. Entries that are left out do not count.
    pub depth: u32,
    /// `None` if the entry leads nowhere in this document.
    pub place: Option<Place>,
    pub expanded: bool,
    /// Whether it is left out, because the page is not there any more.
    is_gone: bool,
    /// Whether there are others below it that are not left out.
    is_branch: bool,
    parent: Option<u32>,
    /// Index after the last entry below this one.
    end: u32,
}

/// Where a section starts in the window.
#[derive(Debug)]
struct Heading {
    page: u32,
    /// Distance from the top of the page in points.
    y: f32,
    entry: u32,
}

/// The outline of a document. Entries are numbered from top to bottom.
#[derive(Debug, Default)]
pub struct Outline {
    entries: Vec<Entry>,
    /// How many of them are not left out.
    count: usize,
    /// Entries whose parents are all open.
    rows: Vec<u32>,
    /// In reading order.
    headings: Vec<Heading>,
}

impl Outline {
    /// Flattens a tree of outline items.
    pub fn new(items: Vec<OutlineItem>, page_count: usize) -> Self {
        let mut entries = Vec::new();
        flatten(items, 0, None, page_count, &mut entries);
        let mut out = Self {
            entries,
            count: 0,
            rows: Vec::new(),
            headings: Vec::new(),
        };
        out.arrange(|place| Some((place.page, place.at.map_or(0.0, |(_, y)| y))));
        out
    }

    /// Brings the outline in line with the pages in the window; `shown` returns the page there
    /// that a place is on and its distance from the top, or `None` if the page has been deleted.
    ///
    /// Places stay those in the opened file.
    pub fn arrange(&mut self, shown: impl Fn(Place) -> Option<(u32, f32)>) {
        self.headings.clear();
        for (e, entry) in self.entries.iter_mut().zip(0..) {
            let heading = e.place.map(&shown);
            e.is_gone = heading == Some(None);
            e.is_branch = false;
            if let Some((page, y)) = heading.flatten() {
                self.headings.push(Heading { page, y, entry });
            }
        }
        // Entries that lead to the same place stay in their order.
        self.headings
            .sort_by(|a, b| a.page.cmp(&b.page).then(a.y.total_cmp(&b.y)));

        for entry in (0..self.entries.len()).rev() {
            let e = &mut self.entries[entry];
            // It has only been there to hold others together.
            let is_empty = e.end as usize > entry + 1 && !e.is_branch;
            e.is_gone |= is_empty && e.place.is_none();
            let has_any = e.is_branch || !e.is_gone;
            if let Some(parent) = e.parent {
                self.entries[parent as usize].is_branch |= has_any;
            }
        }
        for entry in 0..self.entries.len() {
            let parent = self.entries[entry].parent;
            let parent = parent.map(|parent| &self.entries[parent as usize]);
            let depth = parent.map_or(0, |parent| parent.depth + u32::from(!parent.is_gone));
            self.entries[entry].depth = depth;
        }
        self.count = self.entries.iter().filter(|e| !e.is_gone).count();
        self.update_rows();
    }

    /// Returns the number of entries that are not left out.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Returns the entries to show, from top to bottom.
    pub fn rows(&self) -> &[u32] {
        &self.rows
    }

    /// Returns an entry.
    pub fn entry(&self, entry: u32) -> Option<&Entry> {
        self.entries.get(entry as usize)
    }

    /// Returns whether an entry has others below it.
    pub fn has_children(&self, entry: u32) -> bool {
        self.entry(entry).is_some_and(|e| e.is_branch)
    }

    /// Opens or closes a branch. Returns `true` if that changed the rows.
    pub fn set_expanded(&mut self, entry: u32, expanded: bool) -> bool {
        if !self.has_children(entry) {
            return false;
        }
        let e = &mut self.entries[entry as usize];
        if e.expanded == expanded {
            return false;
        }
        e.expanded = expanded;
        self.update_rows();
        true
    }

    /// Returns the entry one level up.
    pub fn parent(&self, entry: u32) -> Option<u32> {
        let mut parent = self.entry(entry)?.parent?;
        while self.entry(parent)?.is_gone {
            parent = self.entry(parent)?.parent?;
        }
        Some(parent)
    }

    /// Returns the row that shows `entry`, or its closest parent if that is closed.
    pub fn row_of(&self, entry: u32) -> Option<usize> {
        // Rows are ascending, and everything between two of them is hidden below the first.
        self.rows
            .partition_point(|&row| row <= entry)
            .checked_sub(1)
    }

    /// Returns the section that a place on a page belongs to.
    ///
    /// That is the last entry in reading order that starts at or above it.
    pub fn section_at(&self, page: u32, y: f32) -> Option<u32> {
        // Destinations are often rounded up a little from the heading.
        const SLACK: f32 = 1.0;
        let after = self
            .headings
            .partition_point(|h| h.page < page || (h.page == page && h.y <= y + SLACK));
        Some(self.headings[after.checked_sub(1)?].entry)
    }

    fn update_rows(&mut self) {
        self.rows.clear();
        let mut next = 0;
        while let Some(e) = self.entries.get(next as usize) {
            if !e.is_gone {
                self.rows.push(next);
            }
            // Those below an entry that is left out are where it would be.
            next = if e.expanded || e.is_gone {
                next + 1
            } else {
                e.end
            };
        }
    }
}

fn flatten(
    items: Vec<OutlineItem>,
    depth: u32,
    parent: Option<u32>,
    page_count: usize,
    out: &mut Vec<Entry>,
) {
    for item in items {
        let index = out.len() as u32;
        let place = match item.target {
            Some(Target::Dest(dest)) => Place::new(&dest, page_count),
            _ => None,
        };
        // Line breaks and runs of spaces are leftovers of the page's layout.
        let title = item.title.split_whitespace().collect::<Vec<_>>().join(" ");
        out.push(Entry {
            title: if title.is_empty() {
                "Untitled".into()
            } else {
                title
            },
            depth,
            place,
            expanded: item.open,
            is_gone: false,
            is_branch: false,
            parent,
            end: 0,
        });
        flatten(item.children, depth + 1, Some(index), page_count, out);
        out[index as usize].end = out.len() as u32;
    }
}

#[cfg(test)]
mod tests {
    use blatt_text::{Destination, Fit, Point};

    use super::*;

    fn item(title: &str, page: usize, y: f32, children: Vec<OutlineItem>) -> OutlineItem {
        OutlineItem {
            title: title.into(),
            target: Some(Target::Dest(Destination {
                page,
                at: Some(Point { x: 0.0, y }),
                fit: Fit::Page,
            })),
            open: false,
            children,
        }
    }

    /// 0 One (1 a, 2 b (3 deep)), 4 Two
    fn outline() -> Outline {
        let b = item("b", 2, 300.0, vec![item("deep", 2, 400.0, vec![])]);
        let one = item("One", 0, 0.0, vec![item("a", 1, 50.0, vec![]), b]);
        Outline::new(vec![one, item(" Two \n words ", 5, 0.0, vec![])], 6)
    }

    #[test]
    fn closed_branches_hide_everything_below() {
        let mut o = outline();
        assert_eq!(o.rows(), [0, 4]);
        assert!(o.set_expanded(0, true));
        assert_eq!(o.rows(), [0, 1, 2, 4]);
        assert!(o.set_expanded(2, true));
        assert_eq!(o.rows(), [0, 1, 2, 3, 4]);
        assert!(o.set_expanded(0, false));
        assert_eq!(o.rows(), [0, 4]);
        // The inner branch is still open when the outer one opens again.
        o.set_expanded(0, true);
        assert_eq!(o.rows(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn leaves_have_nothing_to_open() {
        let mut o = outline();
        assert!(!o.set_expanded(4, true));
        assert!(!o.has_children(1));
        assert!(o.has_children(2));
        assert!(!o.set_expanded(99, true));
    }

    #[test]
    fn hidden_entries_are_represented_by_their_parent() {
        let mut o = outline();
        assert_eq!(o.row_of(3), Some(0));
        o.set_expanded(0, true);
        assert_eq!(o.row_of(3), Some(2));
        assert_eq!(o.row_of(4), Some(3));
        assert_eq!(o.parent(3), Some(2));
        assert_eq!(o.parent(0), None);
    }

    #[test]
    fn the_section_is_the_last_heading_above() {
        let o = outline();
        assert_eq!(o.section_at(0, 0.0), Some(0));
        assert_eq!(o.section_at(1, 10.0), Some(0));
        assert_eq!(o.section_at(1, 49.5), Some(1));
        assert_eq!(o.section_at(2, 350.0), Some(2));
        assert_eq!(o.section_at(4, 0.0), Some(3));
        assert_eq!(o.section_at(9, 0.0), Some(4));
    }

    #[test]
    fn before_the_first_heading_there_is_no_section() {
        let o = Outline::new(vec![item("late", 3, 100.0, vec![])], 9);
        assert_eq!(o.section_at(3, 50.0), None);
        assert_eq!(Outline::default().section_at(0, 0.0), None);
        assert_eq!(Outline::default().len(), 0);
    }

    #[test]
    fn titles_are_tidied() {
        let mut blank = item(" \n", 0, 0.0, vec![]);
        blank.target = Some(Target::Uri("https://example.org".into()));
        let o = Outline::new(vec![blank], 1);
        let e = o.entry(0).unwrap();
        assert_eq!((e.title.as_str(), e.place), ("Untitled", None));
        assert_eq!(outline().entry(4).unwrap().title, "Two words");
    }

    /// Leaves out the entries that lead to these pages, and returns the others with their depth.
    fn without(o: &mut Outline, deleted: &[u32]) -> Vec<(u32, u32)> {
        o.arrange(|place| {
            let is_there = !deleted.contains(&place.page);
            is_there.then_some((place.page, place.at.map_or(0.0, |(_, y)| y)))
        });
        let depth = |&entry: &u32| (entry, o.entry(entry).unwrap().depth);
        o.rows().iter().map(depth).collect()
    }

    #[test]
    fn entries_of_deleted_pages_leave_their_children_behind() {
        let mut o = outline();
        // Although it was closed.
        assert_eq!(without(&mut o, &[0]), [(1, 0), (2, 0), (4, 0)]);
        assert_eq!((o.len(), o.parent(1), o.parent(3)), (4, None, Some(2)));
        assert!(o.has_children(2) && !o.has_children(1));
        // What begins on the page before belongs to none of them.
        assert_eq!(
            (o.section_at(1, 0.0), o.section_at(1, 60.0)),
            (None, Some(1))
        );

        assert_eq!(without(&mut o, &[2]), [(0, 0), (4, 0)]);
        o.set_expanded(0, true);
        assert_eq!(without(&mut o, &[2]), [(0, 0), (1, 1), (4, 0)]);
        assert_eq!(without(&mut o, &[0, 1, 2]), [(4, 0)]);
        assert_eq!(without(&mut o, &[1, 2]), [(0, 0), (4, 0)]);
        assert!(!o.has_children(0));
        assert_eq!(without(&mut o, &[]), [(0, 0), (1, 1), (2, 1), (4, 0)]);
    }

    #[test]
    fn an_entry_that_leads_nowhere_goes_with_all_below_it() {
        let mut part = item(
            "Part",
            0,
            0.0,
            vec![item("a", 1, 0.0, vec![]), item("b", 2, 0.0, vec![])],
        );
        part.target = None;
        part.open = true;
        let mut note = item("Note", 0, 0.0, vec![]);
        note.target = None;
        let mut o = Outline::new(vec![part, note], 3);
        assert_eq!(without(&mut o, &[1]), [(0, 0), (2, 1), (3, 0)]);
        assert_eq!(without(&mut o, &[1, 2]), [(3, 0)]);
        assert_eq!(without(&mut o, &[]), [(0, 0), (1, 1), (2, 1), (3, 0)]);
    }

    #[test]
    fn sections_follow_the_pages() {
        let mut o = outline();
        // The last page comes first.
        o.arrange(|place| Some(((place.page + 1) % 6, place.at?.1)));
        assert_eq!(o.section_at(0, 0.0), Some(4));
        assert_eq!(o.section_at(1, 0.0), Some(0));
        assert_eq!(o.section_at(5, 0.0), Some(3));
    }

    #[test]
    fn places_past_the_end_lead_nowhere() {
        let o = Outline::new(vec![item("x", 6, 0.0, vec![])], 6);
        assert_eq!(o.entry(0).unwrap().place, None);
    }
}
