use crate::{Annotations, Pages};

/// Everything that can be changed in a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub pages: Pages,
    pub annotations: Annotations,
}

impl State {
    /// Creates a document with these pages, of which nobody has changed the annotations.
    pub fn new(pages: Pages) -> Self {
        Self {
            pages,
            annotations: Annotations::default(),
        }
    }
}

impl AsMut<Pages> for State {
    fn as_mut(&mut self) -> &mut Pages {
        &mut self.pages
    }
}
