//! hayro backend for [`blatt_render::Renderer`].
//!
//! hayro is a pure-Rust PDF rasterizer on top of vello_cpu. Its types use `Rc`
//! internally and borrow from the parsed document, so each open document gets
//! its own worker thread that owns hayro's caches. A new worker takes over from
//! time to time, because these caches only ever grow. Unlike PDFium there is no
//! process-wide state: different documents render in parallel, and a panic while
//! rendering a broken file only takes down that document's thread.

mod area;
mod contents;
mod part;
mod recordings;
mod undrawn;

use std::collections::HashMap;
use std::fmt;
use std::panic;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Instant;

use blatt_render::{CancelToken, PdfFile, Priority, Renderer, Size, Tile, TileGrid, TileRequest};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::color::{AlphaColor, Srgb};
use hayro::vello_cpu::{self, PixmapMut, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};

use area::Area;
use contents::Contents;
pub use part::draw_part;
use recordings::Recordings;

/// Shifts every page by a distance too small to see.
///
/// hayro rounds the position of letters, half pixels away from zero. The same
/// letter has a positive position in the tile above and a negative one in the
/// tile below, so without the shift its halves can end up a pixel apart.
const NUDGE: f64 = 0.0001;

/// Number of tiles after which a new worker with an empty cache takes over.
///
/// hayro keeps every letter in every size it has drawn and never forgets any,
/// so its cache grows with each zoom.
const RENEW_AFTER: u32 = 30;
/// The same for tiles in view, which should not wait until the new worker has
/// read all fonts again. Only documents that need no other tiles get this far.
const RENEW_AT_LATEST: u32 = 4 * RENEW_AFTER;

/// Error returned by [`HayroRenderer`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// hayro could not parse the document.
    Load(String),
    /// The document needs a password, or another one than it has got.
    PasswordRequired,
    /// The document's encryption is damaged or of an unknown kind.
    UnsupportedEncryption,
    /// The page index is past the last page.
    PageOutOfRange { page: u32, count: u32 },
    /// The tile lies outside the page at the requested scale.
    TileOutOfRange,
    /// The tile is larger than vello_cpu's 65,535-pixel limit per side.
    TileTooLarge,
    /// The system could not start the document's worker thread.
    Thread(String),
    /// The document's worker thread has stopped, usually after a panic in hayro.
    WorkerGone,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Load(msg) => write!(f, "cannot load PDF: {msg}"),
            Self::PasswordRequired => f.write_str("document needs another password"),
            Self::UnsupportedEncryption => f.write_str("document uses unsupported encryption"),
            Self::PageOutOfRange { page, count } => {
                write!(f, "page {page} out of range, document has {count} pages")
            }
            Self::TileOutOfRange => f.write_str("tile lies outside the page"),
            Self::TileTooLarge => f.write_str("tile exceeds 65,535 pixels per side"),
            Self::Thread(msg) => write!(f, "cannot start a thread: {msg}"),
            Self::WorkerGone => f.write_str("document worker thread has stopped"),
        }
    }
}

impl std::error::Error for Error {}

impl From<LoadPdfError> for Error {
    fn from(e: LoadPdfError) -> Self {
        match e {
            LoadPdfError::Decryption(DecryptionError::PasswordProtected) => Self::PasswordRequired,
            LoadPdfError::Decryption(_) => Self::UnsupportedEncryption,
            LoadPdfError::Invalid => Self::Load(e.to_string()),
        }
    }
}

/// A document opened by [`HayroRenderer`].
///
/// Dropping it closes the channel, which ends the document's worker thread.
pub struct HayroDoc {
    pdf: Arc<Pdf>,
    page_count: u32,
    renderer: HayroRenderer,
    recordings: Arc<Recordings>,
    worker: Mutex<Worker>,
}

/// The thread that renders a document at the moment.
struct Worker {
    jobs: Sender<Job>,
    /// Tiles it has been asked for.
    tiles: u32,
}

impl fmt::Debug for HayroDoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HayroDoc")
            .field("page_count", &self.page_count)
            .finish_non_exhaustive()
    }
}

impl HayroDoc {
    fn new(
        pdf: Arc<Pdf>,
        renderer: HayroRenderer,
        recordings: Arc<Recordings>,
    ) -> Result<Self, Error> {
        Ok(Self {
            page_count: u32::try_from(pdf.pages().len()).unwrap_or(u32::MAX),
            renderer,
            worker: Mutex::new(Worker::start(&pdf, renderer, &recordings)?),
            recordings,
            pdf,
        })
    }

    /// Returns the same document once more, to render several tiles at the same time.
    ///
    /// Unlike documents opened separately, the two do not decode large images twice:
    /// if both need the same one, the second waits for the first.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Thread`] if the system cannot start another thread.
    pub fn share(&self) -> Result<Self, Error> {
        let (pdf, recordings) = (Arc::clone(&self.pdf), Arc::clone(&self.recordings));
        Self::new(pdf, self.renderer, recordings)
    }

    fn call<T>(&self, job: impl FnOnce(Sender<Result<T, Error>>) -> Job) -> Result<T, Error> {
        let (reply, rx) = mpsc::channel();
        let sent = self.worker().jobs.send(job(reply));
        sent.map_err(|_| Error::WorkerGone)?;
        rx.recv().map_err(|_| Error::WorkerGone)?
    }

    /// Counts a tile and replaces the worker, and with it hayro's cache, from time to time.
    ///
    /// The old worker frees its cache on its own thread once it has finished its last job.
    /// That can take 100 ms, but nobody waits for it.
    fn count_tile(&self, priority: Priority) {
        let limit = match priority {
            Priority::Visible => RENEW_AT_LATEST,
            Priority::Neighbor | Priority::Thumbnail => RENEW_AFTER,
        };
        let mut worker = self.worker();
        // Without a new thread, the old one simply carries on.
        if worker.tiles >= limit
            && let Ok(fresh) = Worker::start(&self.pdf, self.renderer, &self.recordings)
        {
            *worker = fresh;
        }
        worker.tiles += 1;
    }

    fn worker(&self) -> MutexGuard<'_, Worker> {
        // Nothing under the lock can leave the worker half changed.
        self.worker.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Worker {
    /// Starts a thread that renders pages of `pdf` until the worker is dropped.
    fn start(
        pdf: &Arc<Pdf>,
        renderer: HayroRenderer,
        recordings: &Arc<Recordings>,
    ) -> Result<Self, Error> {
        let (jobs, rx) = mpsc::channel();
        let (pdf, recordings) = (Arc::clone(pdf), Arc::clone(recordings));
        thread::Builder::new()
            .name("hayro-doc".into())
            .spawn(move || Painter::new(&pdf, renderer, &recordings).run(rx))
            .map_err(|e| Error::Thread(e.to_string()))?;
        Ok(Self { jobs, tiles: 0 })
    }
}

#[derive(Debug)]
enum Job {
    PageSize {
        page: u32,
        reply: Sender<Result<Size, Error>>,
    },
    Render {
        req: TileRequest,
        cancel: CancelToken,
        reply: Sender<Result<Option<Tile>, Error>>,
    },
}

/// [`Renderer`] backed by hayro, with one worker thread per open document.
#[derive(Debug, Clone, Copy, Default)]
pub struct HayroRenderer {
    /// Raster helper threads for [`Priority::Visible`] requests.
    visible_raster_threads: u16,
    /// Raster helper threads for all other requests.
    raster_threads: u16,
}

impl HayroRenderer {
    /// Creates a renderer that rasterizes each tile on its document's worker thread.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a renderer that additionally rasterizes each tile on `threads`
    /// helper threads.
    ///
    /// Only the rasterization step is parallel; interpreting the page stays on
    /// the document's worker thread.
    pub fn with_raster_threads(threads: u16) -> Self {
        Self::with_raster_threads_by_priority(threads, threads)
    }

    /// Creates a renderer that rasterizes [`Priority::Visible`] tiles on
    /// `visible` helper threads and all other tiles on `other`.
    ///
    /// The GUI spike measured 4 and 2 as the best split with three render
    /// threads on six cores: visible tiles sharpen faster after a zoom, while
    /// prefetching does not crowd out the cores.
    pub fn with_raster_threads_by_priority(visible: u16, other: u16) -> Self {
        Self {
            visible_raster_threads: visible,
            raster_threads: other,
        }
    }

    /// Returns the number of raster helper threads used for a request of `priority`.
    pub fn raster_threads_for(&self, priority: Priority) -> u16 {
        match priority {
            Priority::Visible => self.visible_raster_threads,
            Priority::Neighbor | Priority::Thumbnail => self.raster_threads,
        }
    }
}

impl Renderer for HayroRenderer {
    type Doc = HayroDoc;
    type Error = Error;

    fn open(&self, file: &PdfFile) -> Result<HayroDoc, Error> {
        // hayro takes `Arc<T>` with a sized `T`, so the shared slice is wrapped once more.
        let data = Arc::new(Arc::clone(file.data()));
        let pdf = panic::catch_unwind(|| Pdf::new_with_password(data, file.password()))
            .map_err(|_| Error::Load("hayro panicked".into()))??;
        HayroDoc::new(Arc::new(pdf), *self, Arc::default())
    }

    fn page_count(&self, doc: &HayroDoc) -> u32 {
        doc.page_count
    }

    fn page_size(&self, doc: &HayroDoc, page: u32) -> Result<Size, Error> {
        doc.call(|reply| Job::PageSize { page, reply })
    }

    fn render_tile(
        &self,
        doc: &HayroDoc,
        req: &TileRequest,
        cancel: &CancelToken,
    ) -> Result<Option<Tile>, Error> {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        doc.count_tile(req.priority);
        doc.call(|reply| Job::Render {
            req: *req,
            cancel: cancel.clone(),
            reply,
        })
    }
}

/// Renders the pages of one document and keeps what hayro can use again.
struct Painter<'a> {
    pages: &'a [Page<'a>],
    renderer: HayroRenderer,
    /// Shared by all pages, so each font is parsed only once.
    cache: RenderCache<'a>,
    interpreter: InterpreterSettings,
    resources: Resources,
    /// Of the pages drawn so far.
    contents: HashMap<u32, Contents>,
    /// Shared with the other workers of the document.
    recordings: &'a Recordings,
    /// When this worker last used a recording, until it has freed the unused ones.
    recorded: Option<Instant>,
}

impl<'a> Painter<'a> {
    fn new(pdf: &'a Pdf, renderer: HayroRenderer, recordings: &'a Recordings) -> Self {
        Self {
            pages: pdf.pages(),
            renderer,
            cache: RenderCache::new(),
            interpreter: InterpreterSettings::default(),
            resources: Resources::default(),
            contents: HashMap::new(),
            recordings,
            // The worker before this one may have left some.
            recorded: Some(Instant::now()),
        }
    }

    /// Answers jobs until nobody can send any more.
    fn run(&mut self, jobs: Receiver<Job>) {
        while let Some(job) = self.next(&jobs) {
            // A caller that has stopped waiting does not need the answer.
            match job {
                Job::PageSize { page, reply } => {
                    let _ = reply.send(self.page(page).map(size));
                }
                Job::Render { req, cancel, reply } => {
                    let _ = reply.send(self.render(&req, &cancel));
                }
            }
        }
    }

    /// Waits for the next job, and frees recordings that are no longer in use.
    fn next(&mut self, jobs: &Receiver<Job>) -> Option<Job> {
        if let Some(recorded) = self.recorded {
            let left = recordings::KEEP.saturating_sub(recorded.elapsed());
            if !left.is_zero() {
                match jobs.recv_timeout(left) {
                    Err(RecvTimeoutError::Timeout) => {}
                    job => return job.ok(),
                }
            }
            self.recordings.free_unused();
            self.recorded = None;
        }
        jobs.recv().ok()
    }

    fn page(&self, page: u32) -> Result<&'a Page<'a>, Error> {
        let count = self.pages.len() as u32;
        self.pages
            .get(page as usize)
            .ok_or(Error::PageOutOfRange { page, count })
    }

    /// Renders one tile, or nothing if `cancel` is set before the tile is done.
    fn render(&mut self, req: &TileRequest, cancel: &CancelToken) -> Result<Option<Tile>, Error> {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        let page = self.page(req.page)?;
        let grid = TileGrid::with_edge(size(page), req.scale, req.edge);
        let tile = Area::of_tile(&grid, req.col, req.row)?;

        let threads = self.renderer.raster_threads_for(req.priority);
        let rgba = if let Some(area) = self.area_to_record(req.page, page, &grid, &tile) {
            let recording = self.recordings.get(req, &tile, area);
            let Some(mut scene) = recording.scene(cancel) else {
                return Ok(None);
            };
            let area = &recording.area;
            let scene = scene.get_or_insert_with(|| self.draw(page, &grid, area, threads));
            self.recorded = Some(Instant::now());
            self.rasterize(scene, area, &tile, WHITE)
        } else {
            let scene = self.draw(page, &grid, &tile, threads);
            self.rasterize(&scene, &tile, &tile, WHITE)
        };
        if cancel.is_cancelled() {
            return Ok(None);
        }
        Ok(Some(Tile {
            page: req.page,
            scale: req.scale,
            edge: req.edge,
            col: req.col,
            row: req.row,
            width: tile.width.into(),
            height: tile.height.into(),
            rgba,
        }))
    }

    /// Returns the part of the page around `tile` to record, if that pays off.
    fn area_to_record(
        &mut self,
        index: u32,
        page: &Page<'_>,
        grid: &TileGrid,
        tile: &Area,
    ) -> Option<Area> {
        if grid.count() == 1 {
            return None;
        }
        self.contents
            .entry(index)
            .or_insert_with(|| Contents::of(page))
            .area_to_record(grid, tile)
    }

    /// Lets hayro draw `area` of a page, up to the point where pixels are needed.
    ///
    /// The scene will be rasterized on `threads` helper threads.
    fn draw(
        &self,
        page: &'a Page<'a>,
        grid: &TileGrid,
        area: &Area,
        threads: u16,
    ) -> RenderContext {
        let transform = onto(area, grid) * page.initial_transform(true).to_kurbo();

        // Every context starts a thread pool of its own, which takes about 0.5 ms. In
        // return, the number of threads can differ from tile to tile.
        let settings = vello_cpu::RenderSettings {
            num_threads: threads,
            ..Default::default()
        };
        let mut ctx = RenderContext::new_with(area.width, area.height, settings);
        hayro::render_into(
            page,
            &self.cache,
            &self.interpreter,
            &RenderSettings::default(),
            &mut ctx,
            transform,
        );
        undrawn::draw(page, grid, area, &mut ctx);
        ctx.flush();
        ctx
    }

    /// Returns the pixels of `tile` from a scene that shows `area`. The `paper` is white if the area is
    /// larger.
    fn rasterize(
        &mut self,
        scene: &RenderContext,
        area: &Area,
        tile: &Area,
        paper: AlphaColor<Srgb>,
    ) -> Vec<u8> {
        // With an offset, vello_cpu clears the target on a single thread, pixel by pixel.
        // Drawing over white pixels gives the same result sooner.
        let (byte, target_init) = if area == tile {
            (0, TargetInit::Clear(paper))
        } else {
            (255, TargetInit::SrcOver)
        };
        let mut rgba = vec![byte; usize::from(tile.width) * usize::from(tile.height) * 4];
        let target = PixmapMut::new(tile.width, tile.height, &mut rgba)
            .expect("the buffer has the size of the tile");
        let offset = |area: u32, tile: u32| -((tile - area) as i32);
        scene.render_with(
            target,
            &mut self.resources,
            RasterizerSettings {
                target_init,
                offset: (offset(area.x, tile.x), offset(area.y, tile.y)),
                ..Default::default()
            },
        );
        rgba
    }
}

/// Returns how the points of a page, from its top-left corner, get onto the picture of `area`.
fn onto(area: &Area, grid: &TileGrid) -> Affine {
    // Shift the page so the area's top-left corner lands at the origin.
    let offset = |at: u32| NUDGE - f64::from(at);
    Affine::translate((offset(area.x), offset(area.y)))
        * Affine::scale_non_uniform(grid.scale_x, grid.scale_y)
}

fn size(page: &Page<'_>) -> Size {
    let (width, height) = page.render_dimensions();
    Size { width, height }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use blatt_testkit::backend::{self, BLACK_CORNER, a4_with_black_corner, pixel, request};
    use blatt_testkit::locked;
    use blatt_testkit::pdf::{FULL_PAGE, a4, a4_with_image, one_page};

    #[test]
    fn opens_and_reports_page_size() {
        let no_page_1 = Error::PageOutOfRange { page: 1, count: 1 };
        backend::check_page_size(&HayroRenderer::new(), &no_page_1);
    }

    #[test]
    fn tiles_land_at_the_right_place() {
        backend::check_tile_places(&HayroRenderer::new());
    }

    /// A background for other content, with enough pixels to be recorded.
    fn with_photo(extra: &str, content: &str) -> Arc<[u8]> {
        a4_with_image(extra, &format!("{FULL_PAGE} {content}"), (1200, 1700), "")
    }

    /// Compares some tiles with the same pixels of the page rendered in one piece.
    ///
    /// Only the tiles can come from a recording, because one alone needs none.
    fn assert_tiles_match_whole_page(data: Arc<[u8]>, scale: f32, recordings: usize) {
        let r = HayroRenderer::new();
        let doc = r.open(&PdfFile::new(data)).unwrap();
        let page = backend::render(&r, &doc, &backend::whole_page(scale));
        assert_eq!(doc.recordings.count(), 0);
        backend::check_tiles_match(&r, &doc, &page);
        assert_eq!(doc.recordings.count(), recordings);
    }

    #[test]
    fn whole_page_matches_small_tiles() {
        for scale in [1.0, 1.13, 1.6666667] {
            assert_tiles_match_whole_page(a4_with_black_corner(), scale, 0);
            assert_tiles_match_whole_page(with_photo("", BLACK_CORNER), scale, 1);
        }
    }

    #[test]
    fn letters_on_tile_borders_match_the_whole_page() {
        // Around both borders, at every quarter and eighth of a pixel: halves are where the
        // baseline is rounded, odd eighths where the position along the line is.
        for scale in [1.0, 1.13, 1.3333334, 1.6666667] {
            let size = Size {
                width: 595.0,
                height: 842.0,
            };
            // At all but the first scale, the page is stretched.
            let grid = TileGrid::new(size, scale);
            let mut content = String::from("BT /F 14 Tf\n");
            for border in [256.0, 512.0] {
                for i in 0..32 {
                    let baseline = (border - f64::from(i % 16) * 0.25 + 2.0) / grid.scale_y;
                    let (x, y) = (8.0 + f64::from(i) * 18.0, 842.0 - baseline);
                    content += &format!("1 0 0 1 {x} {y} Tm (g) Tj\n");
                    let x = (border - 4.0 + f64::from(i % 8) * 0.125) / grid.scale_x;
                    content += &format!("1 0 0 1 {x} {} Tm (m) Tj\n", 20 + i * 22);
                }
            }
            content += "ET";
            assert_tiles_match_whole_page(a4("", &content), scale, 0);
            assert_tiles_match_whole_page(with_photo("", &content), scale, 1);
        }
    }

    #[test]
    fn black_pages_are_black_up_to_every_edge() {
        let r = HayroRenderer::new();
        let pages = [
            "/MediaBox [0 0 595.276 841.89]",
            "/MediaBox [0 0 612 792]",
            "/MediaBox [0 0 595.276 841.89] /Rotate 90",
            "/MediaBox [0 0 595.276 841.89] /Rotate 180",
            "/MediaBox [0 0 595.276 841.89] /Rotate 270",
            "/MediaBox [0 0 700 900] /CropBox [31.37 17.61 612.913 823.457]",
            "/MediaBox [-30.5 0 700 900] /CropBox [-20.13 17.61 612.9 823.4] /Rotate 90",
            "/MediaBox [0 0 33.3 7.7]",
        ];
        for page in pages {
            let doc = r
                .open(&PdfFile::new(one_page(page, backend::BLACK_PAGE)))
                .unwrap();
            let width = r.page_size(&doc, 0).unwrap().width;
            let zooms = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
            let displays = [1.0, 1.25, 1.5, 2.0];
            let steps = zooms.iter().flat_map(|zoom| displays.map(|d| zoom * d));
            let fitted = (700..1500).step_by(35).map(|px| px as f32 / width);
            backend::check_black_edges(&r, &doc, steps.chain(fitted));
        }
    }

    #[test]
    fn recorded_black_pages_are_black_up_to_every_edge() {
        let r = HayroRenderer::new();
        for extra in ["", "/Rotate 90", "/CropBox [31.37 17.61 512.913 823.457]"] {
            let doc = r
                .open(&PdfFile::new(with_photo(extra, backend::BLACK_PAGE)))
                .unwrap();
            let size = r.page_size(&doc, 0).unwrap();
            for scale in [1.0, 1.13, 1.25, 1.6666667, 1.8833334] {
                let grid = TileGrid::new(size, scale);
                for (col, row) in (0..grid.rows).flat_map(|y| (0..grid.cols).map(move |x| (x, y))) {
                    let req = TileRequest {
                        scale,
                        ..request(col, row)
                    };
                    let tile = r.render_tile(&doc, &req, &CancelToken::new());
                    let tile = tile.unwrap().unwrap();
                    let (pixels, _) = tile.rgba.as_chunks::<4>();
                    let black = pixels.iter().all(|p| *p == [0, 0, 0, 255]);
                    assert!(black, "({col}, {row}) at {scale}, {extra}");
                }
                assert!(doc.recordings.count() > 0);
            }
        }
    }

    #[test]
    fn recordings_follow_the_zoom() {
        let r = HayroRenderer::new();
        let data = with_photo("", BLACK_CORNER);
        let doc = r.open(&PdfFile::new(Arc::clone(&data))).unwrap();
        let tile = |doc: &HayroDoc, scale, col| {
            let req = TileRequest {
                scale,
                ..request(col, 1)
            };
            let tile = r.render_tile(doc, &req, &CancelToken::new());
            tile.unwrap().unwrap().rgba
        };
        for scale in [1.0, 1.5, 1.0, 1.25] {
            // Never seen this page at another zoom.
            let fresh = r.open(&PdfFile::new(Arc::clone(&data))).unwrap();
            for col in [1, 0, 2] {
                assert!(tile(&doc, scale, col) == tile(&fresh, scale, col));
            }
            assert_eq!(doc.recordings.count(), 1, "the old zoom is of no use");
        }
    }

    #[test]
    fn shared_documents_draw_a_recording_once() {
        let r = HayroRenderer::new();
        let first = r.open(&PdfFile::new(with_photo("", BLACK_CORNER))).unwrap();
        let second = first.share().unwrap();
        let apart = r.open(&PdfFile::new(with_photo("", BLACK_CORNER))).unwrap();
        let render = |doc: &HayroDoc, col| {
            let tile = r.render_tile(doc, &request(col, 1), &CancelToken::new());
            tile.unwrap().unwrap().rgba
        };
        thread::scope(|scope| {
            let other = scope.spawn(|| [render(&second, 0), render(&second, 2)]);
            let tiles = [render(&first, 1), render(&first, 2)];
            let others = other.join().unwrap();
            assert!(tiles == [render(&apart, 1), render(&apart, 2)]);
            assert!(others == [render(&apart, 0), render(&apart, 2)]);
        });
        assert_eq!(first.recordings.count(), 1);
        assert!(Arc::ptr_eq(&first.recordings, &second.recordings));
        assert!(!Arc::ptr_eq(&first.recordings, &apart.recordings));

        // It also survives the worker that has drawn it.
        for _ in 0..=RENEW_AFTER {
            let req = TileRequest {
                priority: Priority::Neighbor,
                ..request(0, 0)
            };
            r.render_tile(&first, &req, &CancelToken::new()).unwrap();
        }
        assert!(first.worker().tiles < RENEW_AFTER);
        assert_eq!(first.recordings.count(), 1);
    }

    #[test]
    fn cancelled_tiles_do_not_start_or_wait_for_recordings() {
        let r = HayroRenderer::new();
        let doc = r.open(&PdfFile::new(with_photo("", ""))).unwrap();
        let cancel = CancelToken::new();
        cancel.cancel();
        let tile = |cancel: &CancelToken| r.render_tile(&doc, &request(0, 0), cancel).unwrap();
        assert!(tile(&cancel).is_none());
        assert_eq!(doc.recordings.count(), 0);
        assert!(tile(&CancelToken::new()).is_some());

        // Somebody else keeps the scene busy.
        let grid = TileGrid::new(r.page_size(&doc, 0).unwrap(), 1.0);
        let area = Area::of_tile(&grid, 0, 0).unwrap();
        let recording = doc.recordings.get(&request(0, 0), &area, area);
        let busy = recording.scene(&CancelToken::new()).unwrap();
        let cancel = CancelToken::new();
        thread::scope(|scope| {
            let waiting = scope.spawn(|| tile(&cancel));
            thread::sleep(Duration::from_millis(50));
            assert!(!waiting.is_finished());
            cancel.cancel();
            assert!(waiting.join().unwrap().is_none());
        });
        drop(busy);
        assert!(tile(&CancelToken::new()).is_some());
    }

    #[test]
    fn unused_recordings_are_freed() {
        let r = HayroRenderer::new();
        let doc = r.open(&PdfFile::new(with_photo("", ""))).unwrap();
        let start = Instant::now();
        let tile = r.render_tile(&doc, &request(0, 0), &CancelToken::new());
        assert!(tile.unwrap().is_some());
        assert_eq!(doc.recordings.count(), 1);
        while doc.recordings.count() > 0 {
            assert!(start.elapsed() < Duration::from_secs(20), "still there");
            thread::sleep(Duration::from_millis(10));
        }
        assert!(start.elapsed() >= recordings::KEEP);
    }

    #[test]
    fn rotation_and_crop_box_apply() {
        let r = HayroRenderer::new();
        let tile = |extra: &str| {
            let doc = r.open(&PdfFile::new(a4(extra, BLACK_CORNER))).unwrap();
            let size = r.page_size(&doc, 0).unwrap();
            let whole = TileRequest {
                edge: 1024,
                ..request(0, 0)
            };
            let tile = r.render_tile(&doc, &whole, &CancelToken::new());
            let tile = tile.unwrap().unwrap();
            assert_eq!(
                (tile.width as f32, tile.height as f32),
                (size.width, size.height)
            );
            tile
        };
        let (black, white) = ([0, 0, 0, 255], [255; 4]);

        // Turned clockwise, the top-left corner becomes the top-right one.
        let turned = tile("/Rotate 90");
        assert_eq!((turned.width, turned.height), (842, 595));
        assert_eq!(pixel(&turned, 830, 10), black);
        for (x, y) in [(10, 10), (10, 585), (830, 585)] {
            assert_eq!(pixel(&turned, x, y), white, "({x}, {y})");
        }

        // 100 points off the left and 200 off the top leave 197.5 by 221 of the rectangle.
        let cropped = tile("/CropBox [100 0 595 642]");
        assert_eq!((cropped.width, cropped.height), (495, 642));
        assert_eq!(pixel(&cropped, 190, 215), black);
        assert_eq!(pixel(&cropped, 205, 215), white);
        assert_eq!(pixel(&cropped, 190, 226), white);
    }

    #[test]
    fn a_new_worker_draws_the_same_pixels() {
        let r = HayroRenderer::new();
        let text = "BT /F 14 Tf 50 700 Td (All the same) Tj ET 0.8 0.2 0.1 rg 9 9 400 300 re f";
        let doc = r.open(&PdfFile::new(a4("", text))).unwrap();
        let tile = |(col, row), priority| {
            let req = TileRequest {
                priority,
                ..request(col, row)
            };
            let tile = r.render_tile(&doc, &req, &CancelToken::new());
            tile.unwrap().unwrap().rgba
        };
        let places = [(0, 0), (1, 0), (0, 2), (1, 3)];
        let before = places.map(|place| tile(place, Priority::Visible));
        assert!(before[0].iter().any(|&v| v != 255));

        let mut renewals = Vec::new();
        for i in 5..=2 * RENEW_AFTER + 4 {
            assert!(tile(places[i as usize % 4], Priority::Neighbor) == before[i as usize % 4]);
            if doc.worker().tiles == 1 {
                renewals.push(i);
            }
        }
        assert_eq!(renewals, [RENEW_AFTER + 1, 2 * RENEW_AFTER + 1]);

        // Tiles in view stay with a worker that knows the fonts, but not forever.
        while doc.worker().tiles < RENEW_AT_LATEST {
            tile(places[0], Priority::Visible);
        }
        assert!(tile(places[0], Priority::Visible) == before[0]);
        assert_eq!(doc.worker().tiles, 1);

        // Only the document itself and its worker are left.
        let deadline = Instant::now() + Duration::from_secs(20);
        while Arc::strong_count(&doc.pdf) > 2 {
            assert!(Instant::now() < deadline, "an old worker still runs");
            thread::yield_now();
        }
    }

    #[test]
    fn raster_threads_produce_the_same_pixels() {
        let single = HayroRenderer::new();
        let multi = HayroRenderer::with_raster_threads(4);
        let req = TileRequest {
            edge: 1024,
            ..request(0, 0)
        };
        let cancel = CancelToken::new();
        let a = single.render_tile(
            &single.open(&PdfFile::new(a4_with_black_corner())).unwrap(),
            &req,
            &cancel,
        );
        let b = multi.render_tile(
            &multi.open(&PdfFile::new(a4_with_black_corner())).unwrap(),
            &req,
            &cancel,
        );
        assert_eq!(a.unwrap().unwrap().rgba, b.unwrap().unwrap().rgba);
    }

    #[test]
    fn raster_threads_follow_the_priority() {
        let r = HayroRenderer::with_raster_threads_by_priority(4, 2);
        assert_eq!(r.raster_threads_for(Priority::Visible), 4);
        assert_eq!(r.raster_threads_for(Priority::Neighbor), 2);
        assert_eq!(r.raster_threads_for(Priority::Thumbnail), 2);
        let same = HayroRenderer::with_raster_threads(3);
        assert_eq!(same.raster_threads_for(Priority::Visible), 3);
        assert_eq!(
            HayroRenderer::new().raster_threads_for(Priority::Visible),
            0
        );
    }

    #[test]
    fn priorities_render_the_same_pixels() {
        let r = HayroRenderer::with_raster_threads_by_priority(4, 0);
        let doc = r.open(&PdfFile::new(a4_with_black_corner())).unwrap();
        let cancel = CancelToken::new();
        let visible = TileRequest {
            edge: 1024,
            ..request(0, 0)
        };
        let neighbor = TileRequest {
            priority: Priority::Neighbor,
            ..visible
        };
        let a = r.render_tile(&doc, &visible, &cancel).unwrap().unwrap();
        let b = r.render_tile(&doc, &neighbor, &cancel).unwrap().unwrap();
        assert_eq!(a.rgba, b.rgba);
    }

    #[test]
    fn cancelled_and_out_of_range_requests() {
        backend::check_refused_tiles(&HayroRenderer::new(), &Error::TileOutOfRange);
    }

    #[test]
    fn cancelling_while_a_tile_renders_drops_it() {
        let text = "BT /F 12 Tf 100 700 Td (text) Tj ET";
        // The second one is recorded.
        for file in [a4("", text), with_photo("", text)] {
            let pdf = Pdf::new(Arc::new(file)).unwrap();
            let recordings = Recordings::default();
            let mut painter = Painter::new(&pdf, HayroRenderer::new(), &recordings);
            let cancel = CancelToken::new();
            // hayro asks for the font while it draws the page.
            let fonts = Arc::clone(&painter.interpreter.font_resolver);
            painter.interpreter.font_resolver = {
                let cancel = cancel.clone();
                Arc::new(move |query| {
                    cancel.cancel();
                    fonts(query)
                })
            };

            let req = request(0, 0);
            assert!(!cancel.is_cancelled());
            assert!(painter.render(&req, &cancel).unwrap().is_none());
            assert!(cancel.is_cancelled());
            let again = painter.render(&req, &CancelToken::new()).unwrap();
            assert!(again.is_some(), "the document still renders");
        }
    }

    #[test]
    fn rejects_garbage() {
        let err = HayroRenderer::new()
            .open(&PdfFile::new(*b"not a pdf"))
            .unwrap_err();
        assert!(matches!(err, Error::Load(_)));
    }

    #[test]
    fn a_locked_document_opens_with_either_password() {
        let r = HayroRenderer::new();
        for (name, data) in locked::FILES {
            let file = PdfFile::new(data);
            for password in [locked::USER, locked::OWNER] {
                let doc = r.open(&file.with_password(password)).unwrap();
                assert_eq!(r.page_count(&doc), 2, "{name}");
                // A black box on white.
                let page = backend::render(&r, &doc, &backend::whole_page(1.0));
                assert_eq!(backend::pixel(&page, 100, 35), [0, 0, 0, 255], "{name}");
                assert_eq!(backend::pixel(&page, 100, 250), [255; 4], "{name}");
            }
            for wrong in ["", "schlüssel", "Schlüssel ", "Schluessel", "Ω"] {
                let error = r.open(&file.with_password(wrong)).unwrap_err();
                assert_eq!(error, Error::PasswordRequired, "{name} with {wrong:?}");
            }
        }
    }

    #[test]
    fn a_superfluous_password_does_no_harm() {
        let file = PdfFile::new(a4_with_black_corner()).with_password("anything");
        assert!(HayroRenderer::new().open(&file).is_ok());
    }

    #[test]
    fn tells_why_a_document_stays_closed() {
        let error = |e| Error::from(LoadPdfError::Decryption(e));
        assert_eq!(
            error(DecryptionError::PasswordProtected),
            Error::PasswordRequired
        );
        assert_eq!(
            error(DecryptionError::UnsupportedAlgorithm),
            Error::UnsupportedEncryption
        );
        assert_eq!(
            error(DecryptionError::InvalidEncryption),
            Error::UnsupportedEncryption
        );
        assert!(matches!(LoadPdfError::Invalid.into(), Error::Load(_)));
    }
}
