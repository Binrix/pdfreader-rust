//! The outline as a flat list of rows, with branches to open and close.

use blatt_text::{Destination, OutlineItem, Target};

/// Where an entry leads.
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
    /// 0 for the top level.
    pub depth: u32,
    /// `None` if the entry leads nowhere in this document.
    pub place: Option<Place>,
    pub expanded: bool,
    parent: Option<u32>,
    /// Index after the last entry below this one.
    end: u32,
}

/// Where a section starts.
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
            rows: Vec::new(),
            headings: Vec::new(),
        };
        out.place_headings(|place| place.at);
        out.update_rows();
        out
    }

    /// Brings the headings into the order in which the pages show them; `shown` returns where a
    /// place is on its page.
    ///
    /// Whoever turns a page changes that. What [`entry`](Self::entry) returns stays the same.
    pub fn place_headings(&mut self, shown: impl Fn(Place) -> Option<(f32, f32)>) {
        self.headings = self
            .entries
            .iter()
            .zip(0..)
            .filter_map(|(e, entry)| {
                let place = e.place?;
                Some(Heading {
                    page: place.page,
                    y: shown(place).map_or(0.0, |(_, y)| y),
                    entry,
                })
            })
            .collect();
        // Entries that lead to the same place stay in their order.
        self.headings
            .sort_by(|a, b| a.page.cmp(&b.page).then(a.y.total_cmp(&b.y)));
    }

    /// Returns the number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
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
        self.entry(entry).is_some_and(|e| e.end > entry + 1)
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
        self.entry(entry)?.parent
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
            self.rows.push(next);
            next = if e.expanded { next + 1 } else { e.end };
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

    #[test]
    fn places_past_the_end_lead_nowhere() {
        let o = Outline::new(vec![item("x", 6, 0.0, vec![])], 6);
        assert_eq!(o.entry(0).unwrap().place, None);
    }
}
