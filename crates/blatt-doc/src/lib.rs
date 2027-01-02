//! Document state of Blatt.
//!
//! Every edit is a [`Command`], so built-in features and extensions share the
//! same undo/redo and change tracking. [`History`] holds the state and knows the net
//! changes since the last save; [`ChangeLog`] is the opt-in history that travels with the file.

mod annotations;
mod changelog;
mod fields;
mod history;
mod pages;
mod state;

pub use annotations::{
    AddAnnotations, AnnotationId, Annotations, DeleteAnnotations, EditAnnotations, NewAnnotation,
};
pub use changelog::{ChangeLog, Entry, Recording};
pub use fields::{Fields, FillField};
pub use history::{Change, Command, History, Moment};
pub use pages::{DeletePages, MovePages, PageRef, Pages, RotatePages, Rotation};
pub use state::State;
