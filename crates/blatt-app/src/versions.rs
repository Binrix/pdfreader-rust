//! The document in its latest version, for all render threads.
//!
//! A hayro document renders on one thread, so there is one of them for each render thread. After
//! an edit, all of them are replaced at once: no thread that waits for its next job may keep an
//! old version of a large file in memory.

use std::sync::{Mutex, MutexGuard, PoisonError};

use blatt_render::PdfFile;
use blatt_render_hayro::HayroDoc;

/// A version of the document, ready to be rendered.
pub struct Version {
    /// Counts the edits; 0 is the document as it was opened.
    pub number: u64,
    pub file: PdfFile,
    /// Those that no thread is using.
    docs: Vec<HayroDoc>,
}

impl Version {
    /// Prepares `doc`, which has been opened from `file`, for this many render threads.
    ///
    /// With fewer documents than threads, the others have to open their own.
    pub fn new(number: u64, file: PdfFile, doc: HayroDoc, threads: usize) -> Self {
        let mut version = Self {
            number,
            file,
            docs: vec![doc],
        };
        while version.docs.len() < threads && version.add() {}
        version
    }

    fn add(&mut self) -> bool {
        let more = self.docs.last().and_then(|doc| doc.share().ok());
        let has_more = more.is_some();
        self.docs.extend(more);
        has_more
    }
}

/// The latest [`Version`].
pub struct Latest(Mutex<Version>);

impl Latest {
    pub fn new(version: Version) -> Self {
        Self(Mutex::new(version))
    }

    fn lock(&self) -> MutexGuard<'_, Version> {
        // Nothing under the lock can leave the version half changed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a document for one more thread. Returns `false` if that does not work.
    pub fn add(&self) -> bool {
        self.lock().add()
    }

    /// Takes a document to render with, and the number of its version. There is none if other
    /// threads have them all.
    pub fn take(&self) -> (u64, Option<HayroDoc>) {
        let mut version = self.lock();
        (version.number, version.docs.pop())
    }

    /// Returns a document that has been [taken](Self::take). One of an old version is of no use
    /// any more.
    pub fn give_back(&self, number: u64, doc: HayroDoc) {
        let mut version = self.lock();
        if version.number == number {
            version.docs.push(doc);
        }
    }

    /// Returns the file that the documents are from.
    pub fn file(&self) -> PdfFile {
        self.lock().file.clone()
    }

    /// Returns the number of the version and the file it is from.
    pub fn numbered_file(&self) -> (u64, PdfFile) {
        let version = self.lock();
        (version.number, version.file.clone())
    }

    /// Renders with another version from now on, and returns the old one.
    pub fn replace(&self, version: Version) -> Version {
        std::mem::replace(&mut self.lock(), version)
    }
}

#[cfg(test)]
mod tests {
    use blatt_render::Renderer;
    use blatt_render_hayro::HayroRenderer;

    use super::*;

    fn version(number: u64, threads: usize) -> Version {
        let page = ("/MediaBox [0 0 200 300]", "");
        let file = PdfFile::new(blatt_testkit::pdf::document([page]));
        let doc = HayroRenderer::new().open(&file).unwrap();
        Version::new(number, file, doc, threads)
    }

    #[test]
    fn every_thread_gets_a_document_of_the_latest_version() {
        let latest = Latest::new(version(0, 1));
        assert!(latest.add());
        let taken = [latest.take(), latest.take()];
        assert!(
            taken
                .iter()
                .all(|(number, doc)| *number == 0 && doc.is_some())
        );
        assert!(latest.take().1.is_none() && !latest.add());

        let [(_, first), (_, second)] = taken;
        latest.give_back(0, first.unwrap());
        let old = latest.replace(version(1, 3));
        assert_eq!((old.number, old.docs.len()), (0, 1));
        // It has been rendering all the time.
        latest.give_back(0, second.unwrap());
        for _ in 0..3 {
            let (number, doc) = latest.take();
            assert!(number == 1 && doc.is_some());
        }
        assert!(latest.take().1.is_none());
    }
}
