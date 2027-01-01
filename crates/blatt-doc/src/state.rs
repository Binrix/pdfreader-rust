use crate::{Annotations, Fields, Pages};

/// Everything that can be changed in a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub pages: Pages,
    pub annotations: Annotations,
    /// What is in the fields of the form.
    pub fields: Fields,
}

impl State {
    /// Creates a document with these pages, of which nobody has changed the annotations or filled in
    /// the form.
    pub fn new(pages: Pages) -> Self {
        Self {
            pages,
            annotations: Annotations::default(),
            fields: Fields::default(),
        }
    }
}

impl AsMut<Pages> for State {
    fn as_mut(&mut self) -> &mut Pages {
        &mut self.pages
    }
}
