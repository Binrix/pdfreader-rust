//! What the user has filled in.
//!
//! The fields belong to the form of the opened file, whatever becomes of its pages: one that is on a
//! deleted page still has its value when the page comes back.

use std::collections::{BTreeMap, BTreeSet};

use blatt_pdf::{FieldId, FieldValue};

use crate::{Change, Command, State};

/// The values of fields that somebody has filled in since the file was opened.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fields(BTreeMap<FieldId, FieldValue>);

impl Fields {
    /// Returns what somebody has filled in, or `None` if the field has what the opened file says.
    pub fn get(&self, id: FieldId) -> Option<&FieldValue> {
        self.0.get(&id)
    }

    /// Returns all fields with another value.
    pub fn iter(&self) -> impl Iterator<Item = (FieldId, &FieldValue)> {
        self.0.iter().map(|(id, value)| (*id, value))
    }

    /// Returns whether all are as the opened file has them.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns the fields that have something else in `other`.
    pub fn changed(&self, other: &Self) -> BTreeSet<FieldId> {
        let all = self.0.keys().chain(other.0.keys());
        all.filter(|id| self.get(**id) != other.get(**id))
            .copied()
            .collect()
    }

    fn set(&mut self, id: FieldId, value: Option<FieldValue>) -> Option<FieldValue> {
        match value {
            Some(value) => self.0.insert(id, value),
            None => self.0.remove(&id),
        }
    }
}

/// Fills in one field.
#[derive(Debug)]
pub struct FillField {
    id: FieldId,
    /// The page of the opened file where that has happened.
    page: u32,
    /// What it gets, and what it has had before.
    value: FieldValue,
    before: Option<FieldValue>,
    /// Where the page is in the document, for the change log.
    place: usize,
}

impl FillField {
    /// Gives the field `id` a `value`, which somebody has done on this `page` of the opened file.
    pub fn new(id: FieldId, page: u32, value: FieldValue) -> Self {
        Self {
            id,
            page,
            value,
            before: None,
            place: 0,
        }
    }
}

impl Command<State> for FillField {
    fn label(&self) -> &str {
        "Fill in form"
    }

    fn apply(&mut self, state: &mut State) -> bool {
        if state.fields.get(self.id) == Some(&self.value) {
            return false;
        }
        let mut pages = state.pages.iter();
        self.place = pages.position(|page| page.source == self.page).unwrap_or(0);
        self.before = state.fields.set(self.id, Some(self.value.clone()));
        true
    }

    fn revert(&mut self, state: &mut State) {
        state.fields.set(self.id, self.before.take());
    }

    /// Says where, and nothing about what has been written.
    fn record(&self) -> Change {
        let label = format!("Fill in a field on page {}", self.place + 1);
        Change::new("core.form.fill", label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeletePages, History, MovePages, Pages};

    fn text(text: &str) -> FieldValue {
        FieldValue::text(text)
    }

    #[test]
    fn a_field_gets_back_what_it_has_had() {
        let mut history = History::new(State::new(Pages::from_count(2)));
        let before = history.state().clone();
        assert!(history.execute(Box::new(FillField::new(3, 1, text("one")))));
        assert!(history.execute(Box::new(FillField::new(3, 1, text("two")))));
        assert!(!history.execute(Box::new(FillField::new(3, 1, text("two")))));
        assert_eq!(history.state().fields.get(3), Some(&text("two")));
        assert_eq!(history.state().fields.changed(&before.fields), [3].into());
        history.undo();
        assert_eq!(history.state().fields.get(3), Some(&text("one")));
        history.undo();
        assert_eq!(*history.state(), before);
        assert!(history.redo() && history.redo());
        assert_eq!(history.state().fields.get(3), Some(&text("two")));
    }

    #[test]
    fn values_outlast_their_pages() {
        let mut history = History::new(State::new(Pages::from_count(3)));
        history.execute(Box::new(FillField::new(0, 1, text("one"))));
        history.execute(Box::new(DeletePages::new([1])));
        assert_eq!(history.state().fields.get(0), Some(&text("one")));
        history.undo();
        history.execute(Box::new(MovePages::new([1], 0)));
        history.execute(Box::new(FillField::new(0, 1, text("Secret"))));
        let changes = history.pending_changes();
        let last = changes.last().unwrap();
        assert_eq!(last.label, "Fill in a field on page 1");
        assert!(!format!("{changes:?}{:?}", history.state()).contains("Secret"));
    }
}
