//! What can be changed in a file.

/// Everything that is to be different from the file as it was opened.
///
/// Changes do not build on each other: both ways of writing start from the opened file and need
/// the whole list every time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Changes {
    /// All pages of the new file in their order. Pages that are missing here are left out.
    pub pages: Vec<Page>,
}

impl Changes {
    /// Returns the changes that leave a file with `page_count` pages as it is.
    pub fn none(page_count: usize) -> Self {
        Self {
            pages: (0..page_count).map(Page::new).collect(),
        }
    }
}

/// A page of the new file.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    /// Zero-based index of the page in the opened file. None can be there twice.
    pub source: usize,
    /// Clockwise turns by 90° on top of the rotation that the page already has.
    pub quarter_turns: u8,
    /// New annotations, drawn in this order above the ones that the page already has.
    pub annotations: Vec<Annotation>,
}

impl Page {
    /// Creates a page that looks like the page `source` of the opened file.
    pub fn new(source: usize) -> Self {
        Self {
            source,
            quarter_turns: 0,
            annotations: Vec::new(),
        }
    }

    pub(crate) fn is_changed(&self) -> bool {
        !self.quarter_turns.is_multiple_of(4) || !self.annotations.is_empty()
    }
}

/// Something that is put on a page without changing its content.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Annotation {
    /// Marks text like a felt pen.
    Highlight(Highlight),
}

/// A marking that lets the text shine through.
#[derive(Debug, Clone, PartialEq)]
pub struct Highlight {
    /// The marked areas, usually one for each line of text.
    pub areas: Vec<Rect>,
    /// Red, green and blue.
    pub color: [u8; 3],
}

/// An area with `x0 < x1` and `y0 < y1`, in points from the top-left corner of the page.
///
/// It is where the opened file shows it: in the crop box after `/Rotate`, with y pointing down.
/// `blatt-text` and `blatt-render` use the same coordinates. The quarter turns of the changes
/// turn an annotation together with its page and do not count here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}
