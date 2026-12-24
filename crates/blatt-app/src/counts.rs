//! Counts the matches before each page while more pages are being searched.

/// How many matches each page has.
///
/// A list of all matches asks which one is in a row, and where a match is in the list, for
/// every row and every frame. Adding up the pages each time would take longer the more of them
/// there are, so partial sums are kept in a Fenwick tree.
#[derive(Debug, Clone, Default)]
pub struct Counts {
    /// Entry `i`, counted from 1, has the sum of the last `i & i.wrapping_neg()` pages up to it.
    sums: Vec<usize>,
    total: usize,
    pages: usize,
}

impl Counts {
    /// Creates counts of nothing for this many pages.
    pub fn new(page_count: usize) -> Self {
        Self {
            sums: vec![0; page_count + 1],
            total: 0,
            pages: 0,
        }
    }

    /// Adds matches to a page that had none.
    pub fn add(&mut self, page: usize, count: usize) {
        self.total += count;
        self.pages += usize::from(count > 0);
        let mut at = page + 1;
        while let Some(sum) = self.sums.get_mut(at) {
            *sum += count;
            at += at & at.wrapping_neg();
        }
    }

    /// Returns the number of matches on all pages.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Returns the number of pages with matches.
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// Returns the number of matches on the pages before `page`.
    pub fn before(&self, page: usize) -> usize {
        let mut at = page.min(self.sums.len().saturating_sub(1));
        let mut sum = 0;
        while at > 0 {
            sum += self.sums[at];
            at &= at - 1;
        }
        sum
    }

    /// Returns the page that has the match number `nth`, and its number on that page.
    pub fn find(&self, nth: usize) -> Option<(usize, usize)> {
        if nth >= self.total {
            return None;
        }
        let (mut page, mut rest) = (0, nth);
        let mut step = self.sums.len().next_power_of_two();
        while step > 0 {
            if let Some(&sum) = self.sums.get(page + step)
                && sum <= rest
            {
                page += step;
                rest -= sum;
            }
            step /= 2;
        }
        Some((page, rest))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_match_is_found_on_its_page() {
        for pages in [1, 2, 7, 8, 9, 100] {
            let of = |page: usize| page * 7 % 4;
            let mut counts = Counts::new(pages);
            // In any order, as several threads report them.
            for page in (0..pages).step_by(2).chain((1..pages).step_by(2)) {
                counts.add(page, of(page));
            }
            let all: Vec<(usize, usize)> = (0..pages)
                .flat_map(|page| (0..of(page)).map(move |index| (page, index)))
                .collect();
            assert_eq!(counts.total(), all.len());
            assert_eq!(counts.pages(), (0..pages).filter(|&p| of(p) > 0).count());
            for (nth, &(page, index)) in all.iter().enumerate() {
                assert_eq!(counts.find(nth), Some((page, index)));
                assert_eq!(counts.before(page) + index, nth);
            }
            assert_eq!(counts.find(all.len()), None);
            assert_eq!(counts.before(pages), all.len());
        }
    }

    #[test]
    fn without_pages_there_is_nothing() {
        for counts in [Counts::default(), Counts::new(0)] {
            assert_eq!((counts.total(), counts.before(3)), (0, 0));
            assert_eq!(counts.find(0), None);
        }
    }
}
