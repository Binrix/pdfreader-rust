//! Which pages are printed, and in which order.

/// The pages to print. They are counted from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    All,
    /// The page that is being read.
    Current(u32),
    /// First and last page of each range, in the order the user has typed them.
    Ranges(Vec<(u32, u32)>),
}

impl Selection {
    /// Returns the pages of a document with `count` pages; others do not exist.
    ///
    /// Pages the user names twice come twice, and a range that ends before it begins runs
    /// backwards.
    pub fn pages(&self, count: u32) -> Vec<u32> {
        let mut pages = Vec::new();
        match self {
            Self::All => pages.extend(0..count),
            Self::Current(page) => pages.extend((*page < count).then_some(*page)),
            Self::Ranges(ranges) => {
                for &(first, last) in ranges {
                    let end = first.max(last).saturating_add(1).min(count);
                    let range = first.min(last)..end;
                    if first <= last {
                        pages.extend(range);
                    } else {
                        pages.extend(range.rev());
                    }
                }
            }
        }
        pages
    }
}

/// Copies that the printer does not make by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Copies {
    pub count: u32,
    /// Whether a copy is complete before the next one begins.
    pub is_collated: bool,
}

impl Copies {
    pub const ONE: Self = Self {
        count: 1,
        is_collated: true,
    };
}

/// Returns the sides to print one after another; `None` is one that stays empty.
///
/// With paper printed on both sides, the next copy would otherwise begin on the back of the
/// last page, and copies of a page would end up on the two sides of a sheet.
pub fn sides(
    pages: &[u32],
    copies: Copies,
    on_both_sides: bool,
) -> impl ExactSizeIterator<Item = Option<u32>> + '_ {
    let count = copies.count.max(1) as usize;
    let is_collated = copies.is_collated || on_both_sides;
    let needs_filler = on_both_sides && count > 1 && pages.len() % 2 == 1;
    let copy = pages.len() + usize::from(needs_filler);
    // Nobody needs an empty side at the very end.
    let total = (copy * count).saturating_sub(usize::from(needs_filler));
    (0..total).map(move |side| {
        let at = if is_collated {
            side % copy
        } else {
            side / count
        };
        pages.get(at).copied()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages(ranges: &[(u32, u32)]) -> Vec<u32> {
        Selection::Ranges(ranges.to_vec()).pages(10)
    }

    fn sides_of(pages: &[u32], count: u32, is_collated: bool, both: bool) -> Vec<Option<u32>> {
        let sides = sides(pages, Copies { count, is_collated }, both);
        let length = sides.len();
        let sides: Vec<_> = sides.collect();
        assert_eq!(sides.len(), length);
        sides
    }

    #[test]
    fn all_pages_or_the_current_one() {
        assert_eq!(Selection::All.pages(3), [0, 1, 2]);
        assert_eq!(Selection::Current(2).pages(3), [2]);
        assert_eq!(Selection::Current(3).pages(3), []);
        assert_eq!(Selection::All.pages(0), []);
    }

    #[test]
    fn ranges_come_as_typed() {
        assert_eq!(pages(&[(7, 8), (0, 2), (1, 1)]), [7, 8, 0, 1, 2, 1]);
        assert_eq!(pages(&[(4, 2)]), [4, 3, 2]);
        assert_eq!(pages(&[]), []);
    }

    #[test]
    fn pages_past_the_end_are_left_out() {
        assert_eq!(pages(&[(8, 40), (12, 14)]), [8, 9]);
        assert_eq!(pages(&[(u32::MAX, 8)]), [9, 8]);
        assert_eq!(pages(&[(0, u32::MAX)]).len(), 10);
    }

    #[test]
    fn copies_are_collated_or_not() {
        let some = |pages: &[u32]| pages.iter().copied().map(Some).collect::<Vec<_>>();
        assert_eq!(sides_of(&[4, 5], 1, true, false), some(&[4, 5]));
        assert_eq!(sides_of(&[4, 5], 3, true, false), some(&[4, 5, 4, 5, 4, 5]));
        assert_eq!(
            sides_of(&[4, 5], 3, false, false),
            some(&[4, 4, 4, 5, 5, 5])
        );
        assert_eq!(sides_of(&[4], 0, false, false), some(&[4]));
        assert_eq!(sides_of(&[], 3, true, true), []);
    }

    #[test]
    fn every_copy_begins_on_a_sheet_of_its_own() {
        let odd = [Some(0), Some(1), Some(2), None, Some(0), Some(1), Some(2)];
        assert_eq!(sides_of(&[0, 1, 2], 2, true, true), odd);
        // One after another, both copies of page 1 would share a sheet.
        assert_eq!(sides_of(&[0, 1, 2], 2, false, true), odd);
        assert_eq!(sides_of(&[0, 1], 2, true, true).len(), 4);
        assert_eq!(sides_of(&[0, 1, 2], 1, true, true).len(), 3);
    }
}
