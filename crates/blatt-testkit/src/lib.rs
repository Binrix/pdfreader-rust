//! What the tests of several crates share: a writer for small PDF files and
//! checks that every rendering backend has to pass.
//!
//! The files are valid. `blatt-pdf` builds broken ones for itself.

pub mod backend;
pub mod damage;
pub mod discussion;
pub mod form;
pub mod locked;
pub mod pdf;
