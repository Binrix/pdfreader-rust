//! PDFium backend for [`blatt_render::Renderer`].
//!
//! PDFium is not thread-safe, and pdfium-render serializes every call behind a
//! process-wide lock anyway. So a single worker thread owns the library and all
//! open documents, and every trait call is a message to that thread. Callers on
//! other threads never touch PDFium directly.
//!
//! Parallel rendering with PDFium therefore needs several *processes*, not threads.

use std::collections::HashMap;
use std::fmt;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use blatt_render::{CancelToken, PdfFile, Renderer, Size, Tile, TileGrid, TileRequest};
use pdfium_render::prelude::*;

/// Error returned by [`PdfiumRenderer`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The PDFium library could not be loaded or was already loaded in this process.
    Library(String),
    /// PDFium rejected the document or failed to render.
    Pdfium(String),
    /// The document needs a password, or another one than it has got.
    PasswordRequired,
    /// The page index is past the last page.
    PageOutOfRange { page: u32, count: u32 },
    /// The tile lies outside the page at the requested scale.
    TileOutOfRange,
    /// The worker thread has stopped, so no further calls can succeed.
    WorkerGone,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Library(msg) => write!(f, "cannot load PDFium: {msg}"),
            Self::Pdfium(msg) => write!(f, "PDFium error: {msg}"),
            Self::PasswordRequired => f.write_str("document needs another password"),
            Self::PageOutOfRange { page, count } => {
                write!(f, "page {page} out of range, document has {count} pages")
            }
            Self::TileOutOfRange => f.write_str("tile lies outside the page"),
            Self::WorkerGone => f.write_str("PDFium worker thread has stopped"),
        }
    }
}

impl std::error::Error for Error {}

impl From<PdfiumError> for Error {
    fn from(e: PdfiumError) -> Self {
        match e {
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                Self::PasswordRequired
            }
            _ => Self::Pdfium(format!("{e:?}")),
        }
    }
}

/// A document opened by [`PdfiumRenderer`]. Closes the document when dropped.
#[derive(Debug)]
pub struct PdfiumDoc {
    id: u64,
    page_count: u32,
    jobs: Sender<Job>,
}

impl Drop for PdfiumDoc {
    fn drop(&mut self) {
        // A stopped worker has already released every document.
        let _ = self.jobs.send(Job::Close { id: self.id });
    }
}

#[derive(Debug)]
enum Job {
    Open {
        id: u64,
        file: PdfFile,
        reply: Sender<Result<u32, Error>>,
    },
    PageSize {
        id: u64,
        page: u32,
        reply: Sender<Result<Size, Error>>,
    },
    Render {
        id: u64,
        req: TileRequest,
        cancel: CancelToken,
        reply: Sender<Result<Option<Tile>, Error>>,
    },
    Close {
        id: u64,
    },
}

/// [`Renderer`] backed by PDFium on a dedicated worker thread.
///
/// pdfium-render binds the library once per process, so only one
/// `PdfiumRenderer` can ever be created in a process.
#[derive(Debug)]
pub struct PdfiumRenderer {
    jobs: Sender<Job>,
    next_id: AtomicU64,
}

impl PdfiumRenderer {
    /// Loads the PDFium library at `library` and starts the worker thread.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Library`] if the library cannot be loaded, or if PDFium
    /// was already bound earlier in this process.
    pub fn new(library: impl Into<PathBuf>) -> Result<Self, Error> {
        let library = library.into();
        let (jobs, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        thread::Builder::new()
            .name("pdfium".into())
            .spawn(move || worker(&library, rx, ready_tx))
            .map_err(|e| Error::Library(e.to_string()))?;
        ready_rx.recv().map_err(|_| Error::WorkerGone)??;
        Ok(Self {
            jobs,
            next_id: AtomicU64::new(1),
        })
    }

    /// Returns the platform-specific library path inside `dir`, such as `dir/pdfium.dll` on Windows.
    pub fn library_in(dir: impl AsRef<Path>) -> PathBuf {
        Pdfium::pdfium_platform_library_name_at_path(dir.as_ref())
    }

    fn call<T>(&self, job: impl FnOnce(Sender<Result<T, Error>>) -> Job) -> Result<T, Error> {
        let (reply, rx) = mpsc::channel();
        self.jobs.send(job(reply)).map_err(|_| Error::WorkerGone)?;
        rx.recv().map_err(|_| Error::WorkerGone)?
    }
}

impl Renderer for PdfiumRenderer {
    type Doc = PdfiumDoc;
    type Error = Error;

    fn open(&self, file: &PdfFile) -> Result<PdfiumDoc, Error> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let file = file.clone();
        let page_count = self.call(|reply| Job::Open { id, file, reply })?;
        Ok(PdfiumDoc {
            id,
            page_count,
            jobs: self.jobs.clone(),
        })
    }

    fn page_count(&self, doc: &PdfiumDoc) -> u32 {
        doc.page_count
    }

    fn page_size(&self, doc: &PdfiumDoc, page: u32) -> Result<Size, Error> {
        self.call(|reply| Job::PageSize {
            id: doc.id,
            page,
            reply,
        })
    }

    fn render_tile(
        &self,
        doc: &PdfiumDoc,
        req: &TileRequest,
        cancel: &CancelToken,
    ) -> Result<Option<Tile>, Error> {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        self.call(|reply| Job::Render {
            id: doc.id,
            req: *req,
            cancel: cancel.clone(),
            reply,
        })
    }
}

fn worker(library: &Path, jobs: Receiver<Job>, ready: Sender<Result<(), Error>>) {
    let bindings = match Pdfium::bind_to_library(library) {
        Ok(bindings) => bindings,
        Err(e) => {
            let _ = ready.send(Err(Error::Library(format!("{}: {e:?}", library.display()))));
            return;
        }
    };
    let pdfium = Pdfium::new(bindings);
    if ready.send(Ok(())).is_err() {
        return;
    }

    // Declaration order matters: drop runs in reverse, and PDFium needs pages
    // closed before their document and documents before the library.
    let mut docs: HashMap<u64, PdfDocument<'_>> = HashMap::new();
    let mut pages = PageCache::default();

    for job in jobs {
        match job {
            Job::Open { id, file, reply } => {
                let password = Some(file.password()).filter(|password| !password.is_empty());
                // A cursor over the shared bytes lets PDFium read blocks on demand without copying the file.
                let data = Cursor::new(Arc::clone(file.data()));
                let result = pdfium
                    .load_pdf_from_reader(data, password)
                    .map_err(Error::from)
                    .map(|doc| {
                        let count = page_count(&doc);
                        docs.insert(id, doc);
                        count
                    });
                let _ = reply.send(result);
            }
            Job::PageSize { id, page, reply } => {
                let result = pages.get(&docs, id, page).map(|p| Size {
                    width: p.width().value,
                    height: p.height().value,
                });
                let _ = reply.send(result);
            }
            Job::Render {
                id,
                req,
                cancel,
                reply,
            } => {
                let result = if cancel.is_cancelled() {
                    Ok(None)
                } else {
                    pages
                        .get(&docs, id, req.page)
                        .and_then(|p| render(p, &req, &cancel))
                };
                let _ = reply.send(result);
            }
            Job::Close { id } => {
                pages.evict_document(id);
                docs.remove(&id);
            }
        }
    }
}

// Loading a page makes PDFium parse its whole content stream, which costs far
// more than rasterizing one tile. All tiles of a page must reuse one load.
const PAGE_CACHE_SIZE: usize = 8;

#[derive(Default)]
struct PageCache<'a> {
    // Most recently used first.
    entries: Vec<(u64, u32, PdfPage<'a>)>,
}

impl<'a> PageCache<'a> {
    fn get(
        &mut self,
        docs: &HashMap<u64, PdfDocument<'a>>,
        id: u64,
        page: u32,
    ) -> Result<&PdfPage<'a>, Error> {
        match self
            .entries
            .iter()
            .position(|(d, p, _)| *d == id && *p == page)
        {
            Some(i) => {
                let hit = self.entries.remove(i);
                self.entries.insert(0, hit);
            }
            None => {
                let loaded = load_page(docs, id, page)?;
                self.entries.insert(0, (id, page, loaded));
                self.entries.truncate(PAGE_CACHE_SIZE);
            }
        }
        Ok(&self.entries[0].2)
    }

    fn evict_document(&mut self, id: u64) {
        self.entries.retain(|(d, _, _)| *d != id);
    }
}

fn page_count(doc: &PdfDocument<'_>) -> u32 {
    u32::try_from(doc.pages().len()).unwrap_or(0)
}

fn load_page<'a>(
    docs: &HashMap<u64, PdfDocument<'a>>,
    id: u64,
    page: u32,
) -> Result<PdfPage<'a>, Error> {
    let doc = docs
        .get(&id)
        .ok_or_else(|| Error::Pdfium(format!("unknown document {id}")))?;
    let count = page_count(doc);
    if page >= count {
        return Err(Error::PageOutOfRange { page, count });
    }
    let index = PdfPageIndex::try_from(page).map_err(|_| Error::PageOutOfRange { page, count })?;
    Ok(doc.pages().get(index)?)
}

fn render(
    page: &PdfPage<'_>,
    req: &TileRequest,
    cancel: &CancelToken,
) -> Result<Option<Tile>, Error> {
    let size = Size {
        width: page.width().value,
        height: page.height().value,
    };
    let grid = TileGrid::with_edge(size, req.scale, req.edge);
    let (width, height) = grid.tile_size(req.col, req.row);
    if width == 0 || height == 0 {
        return Err(Error::TileOutOfRange);
    }
    let px = |v: u32| Pixels::try_from(v).map_err(|_| Error::TileOutOfRange);

    // A negative origin shifts the page so that only this tile lands in the
    // tile-sized bitmap. Unlike clipping or matrix transforms it keeps form fields.
    let config = PdfRenderConfig::new()
        .scale_page_width_by_factor(grid.scale_x as f32)
        .scale_page_height_by_factor(grid.scale_y as f32)
        .set_origin(
            -px(req.col.saturating_mul(req.edge))?,
            -px(req.row.saturating_mul(req.edge))?,
        )
        .set_clear_color(PdfColor::WHITE)
        .render_annotations(true);
    let mut bitmap = PdfBitmap::empty(px(width)?, px(height)?, PdfBitmapFormat::BGRA)?;
    page.render_into_bitmap_with_config(&mut bitmap, &config)?;

    if cancel.is_cancelled() {
        return Ok(None);
    }
    Ok(Some(Tile {
        page: req.page,
        scale: req.scale,
        edge: req.edge,
        col: req.col,
        row: req.row,
        width,
        height,
        rgba: bitmap.as_rgba_bytes(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use blatt_testkit::{backend, locked, pdf::one_page};
    use std::sync::OnceLock;

    const NEEDS_PDFIUM: &str =
        "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored";

    // PDFium can be bound only once per process, so all tests share one renderer.
    fn renderer() -> &'static PdfiumRenderer {
        static RENDERER: OnceLock<PdfiumRenderer> = OnceLock::new();
        RENDERER.get_or_init(|| {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.pdfium");
            PdfiumRenderer::new(PdfiumRenderer::library_in(dir)).expect(NEEDS_PDFIUM)
        })
    }

    #[test]
    #[ignore = "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored"]
    fn opens_and_reports_page_size() {
        let no_page_1 = Error::PageOutOfRange { page: 1, count: 1 };
        backend::check_page_size(renderer(), &no_page_1);
    }

    #[test]
    #[ignore = "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored"]
    fn tiles_land_at_the_right_place() {
        backend::check_tile_places(renderer());
    }

    #[test]
    #[ignore = "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored"]
    fn whole_page_matches_small_tiles() {
        let r = renderer();
        let doc = r
            .open(&PdfFile::new(backend::a4_with_black_corner()))
            .unwrap();
        let page = backend::render(r, &doc, &backend::whole_page(1.0));
        backend::check_tiles_match(r, &doc, &page);
    }

    #[test]
    #[ignore = "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored"]
    fn black_pages_are_black_up_to_every_edge() {
        let r = renderer();
        let data = one_page("/MediaBox [0 0 595.276 841.89]", backend::BLACK_PAGE);
        let doc = r.open(&PdfFile::new(data)).unwrap();
        backend::check_black_edges(r, &doc, (10..60).map(|i| i as f32 * 0.043));
    }

    #[test]
    #[ignore = "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored"]
    fn cancelled_and_out_of_range_requests() {
        backend::check_refused_tiles(renderer(), &Error::TileOutOfRange);
    }

    #[test]
    #[ignore = "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored"]
    fn a_locked_document_opens_with_either_password() {
        for (name, data) in locked::FILES {
            let file = PdfFile::new(data);
            for password in [locked::USER, locked::OWNER] {
                let doc = renderer().open(&file.with_password(password)).unwrap();
                assert_eq!(renderer().page_count(&doc), 2, "{name}");
            }
            for wrong in ["", "Schluessel"] {
                let error = renderer().open(&file.with_password(wrong)).unwrap_err();
                assert_eq!(error, Error::PasswordRequired, "{name}");
            }
        }
    }

    #[test]
    #[ignore = "needs PDFium: run tools/fetch-pdfium.ps1, then cargo test -- --ignored"]
    fn rejects_garbage() {
        let err = renderer().open(&PdfFile::new(*b"not a pdf")).unwrap_err();
        assert!(matches!(err, Error::Pdfium(_)));
    }
}
