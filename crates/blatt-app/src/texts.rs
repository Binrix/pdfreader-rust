//! The text of the pages read so far, kept for the next search.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use blatt_text::SearchText;

/// Memory for the text of one document, half of what the viewer may keep in
/// tiles. The longest document of the test corpus takes 69 MB for 1,298 dense
/// pages, so this lasts for about 2,400 of them. Every search reads the pages
/// beyond that again.
pub const LIMIT: usize = 128 << 20;

/// What searches need of each page, up to a limit; shared by the search threads.
pub struct PageTexts {
    pages: Vec<OnceLock<SearchText>>,
    /// Bytes left.
    free: AtomicUsize,
}

impl PageTexts {
    /// Makes room for `limit` bytes of text.
    pub fn new(page_count: usize, limit: usize) -> Self {
        Self {
            pages: vec![OnceLock::new(); page_count],
            free: AtomicUsize::new(limit),
        }
    }

    /// Returns the text of a page if it is there.
    pub fn get(&self, page: usize) -> Option<&SearchText> {
        self.pages.get(page)?.get()
    }

    /// Keeps the text of a page if it still fits.
    pub fn keep(&self, page: usize, text: SearchText) {
        let Some(slot) = self.pages.get(page) else {
            return;
        };
        let size = text.size();
        let take = |free: usize| free.checked_sub(size);
        let order = Ordering::Relaxed;
        if self.free.try_update(order, order, take).is_ok() && slot.set(text).is_err() {
            self.free.fetch_add(size, order);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_kept_up_to_the_limit() {
        let text = SearchText::default();
        let texts = PageTexts::new(4, 2 * text.size());
        for page in [2, 0, 1] {
            texts.keep(page, text.clone());
        }
        let kept: Vec<bool> = (0..4).map(|page| texts.get(page).is_some()).collect();
        assert_eq!(kept, [true, false, true, false]);
    }

    #[test]
    fn a_page_takes_its_memory_only_once() {
        let text = SearchText::default();
        let texts = PageTexts::new(2, 2 * text.size());
        texts.keep(0, text.clone());
        texts.keep(0, text.clone());
        texts.keep(9, text.clone());
        texts.keep(1, text);
        assert!(texts.get(1).is_some() && texts.get(9).is_none());
    }
}
