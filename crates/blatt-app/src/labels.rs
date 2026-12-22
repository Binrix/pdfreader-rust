//! Page labels: what a document calls its pages, such as “iv” or “A-3”.

/// The labels of a document's pages; plain numbers if it defines none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Labels(Vec<String>);

impl Labels {
    /// Takes the labels of all pages.
    ///
    /// Labels that only repeat the page numbers are as good as none.
    pub fn new(labels: Option<Vec<String>>) -> Self {
        let labels = labels.unwrap_or_default();
        let plain = labels
            .iter()
            .enumerate()
            .all(|(i, label)| *label == (i + 1).to_string());
        Self(if plain { Vec::new() } else { labels })
    }

    /// Returns whether the pages are simply numbered.
    pub fn is_plain(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns what to call a page.
    pub fn of(&self, page: u32) -> String {
        match self.0.get(page as usize) {
            // A page can have an empty label; its number is better than nothing.
            Some(label) if !label.trim().is_empty() => label.clone(),
            _ => (u64::from(page) + 1).to_string(),
        }
    }

    /// Returns the page the user means by `text`, or `None` if it means nothing.
    ///
    /// Labels win over page numbers: in a book with a preface, “5” is the
    /// page with that number on it. Numbers past the end mean the last page.
    pub fn find(&self, text: &str, page_count: u32) -> Option<u32> {
        let text = text.trim();
        if text.is_empty() || page_count == 0 {
            return None;
        }
        let exact = self.0.iter().position(|l| l.trim() == text);
        let label = exact.or_else(|| {
            let lower = text.to_lowercase();
            self.0.iter().position(|l| l.trim().to_lowercase() == lower)
        });
        if let Some(page) = label {
            return Some((page as u32).min(page_count - 1));
        }
        if !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // A number too large for the type is still a page past the end.
        let number = text.parse::<u32>().unwrap_or(u32::MAX);
        Some(number.clamp(1, page_count) - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Labels {
        let labels = ["i", "ii", "1", "2", "", "A-1", "a-1"];
        Labels::new(Some(labels.map(String::from).to_vec()))
    }

    #[test]
    fn without_labels_pages_are_numbered() {
        for labels in [None, Some(vec!["1".into(), "2".into()])] {
            let l = Labels::new(labels);
            assert!(l.is_plain());
            assert_eq!(l.of(4), "5");
            assert_eq!(l.find(" 3 ", 9), Some(2));
        }
    }

    #[test]
    fn labels_win_over_numbers() {
        let b = book();
        assert_eq!(b.find("1", 7), Some(2));
        assert_eq!(b.find("II", 7), Some(1));
        assert_eq!(b.find("5", 7), Some(4), "no such label");
        assert_eq!(b.of(1), "ii");
        assert_eq!(b.of(4), "5");
    }

    #[test]
    fn case_decides_only_between_labels_that_differ_in_nothing_else() {
        assert_eq!(book().find("a-1", 7), Some(6));
        assert_eq!(book().find("A-1", 7), Some(5));
    }

    #[test]
    fn odd_input_is_harmless() {
        let l = Labels::default();
        assert_eq!(l.find("999", 7), Some(6));
        assert_eq!(l.find("0", 7), Some(0));
        assert_eq!(l.find("99999999999999999999", 7), Some(6));
        for text in ["", " ", "x", "-1", "1.5"] {
            assert_eq!(l.find(text, 7), None, "{text:?}");
        }
        assert_eq!(l.find("1", 0), None);
    }
}
