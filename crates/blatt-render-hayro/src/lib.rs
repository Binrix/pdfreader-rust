//! hayro backend for [`blatt_render::Renderer`].
//!
//! hayro is a pure-Rust PDF rasterizer on top of vello_cpu. Its types use `Rc`
//! internally and borrow from the parsed document, so each open document gets
//! its own worker thread that owns hayro's caches. A new worker takes over from
//! time to time, because these caches only ever grow. Unlike PDFium there is no process-wide state: different documents render in
//! parallel, and a panic while rendering a broken file only takes down that
//! document's thread.

use std::fmt;
use std::panic;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use blatt_render::{CancelToken, Priority, Renderer, Size, Tile, TileGrid, TileRequest};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{self, PixmapMut, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{RenderCache, RenderSettings};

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
    /// The document cannot be opened without a password.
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
            Self::PasswordRequired => f.write_str("document is protected by a password"),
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
            && let Ok(fresh) = Worker::start(&self.pdf, self.renderer)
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
    fn start(pdf: &Arc<Pdf>, renderer: HayroRenderer) -> Result<Self, Error> {
        let (jobs, rx) = mpsc::channel();
        let pdf = Arc::clone(pdf);
        thread::Builder::new()
            .name("hayro-doc".into())
            .spawn(move || Painter::new(&pdf, renderer).run(rx))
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

    fn open(&self, data: Arc<[u8]>) -> Result<HayroDoc, Error> {
        // hayro takes `Arc<T>` with a sized `T`, so the shared slice is wrapped once more.
        let pdf = panic::catch_unwind(|| Pdf::new(Arc::new(data)))
            .map_err(|_| Error::Load("hayro panicked".into()))??;
        let pdf = Arc::new(pdf);
        Ok(HayroDoc {
            page_count: u32::try_from(pdf.pages().len()).unwrap_or(u32::MAX),
            renderer: *self,
            worker: Mutex::new(Worker::start(&pdf, *self)?),
            pdf,
        })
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
}

impl<'a> Painter<'a> {
    fn new(pdf: &'a Pdf, renderer: HayroRenderer) -> Self {
        Self {
            pages: pdf.pages(),
            renderer,
            cache: RenderCache::new(),
            interpreter: InterpreterSettings::default(),
            resources: Resources::default(),
        }
    }

    /// Answers jobs until nobody can send any more.
    fn run(&mut self, jobs: Receiver<Job>) {
        for job in jobs {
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
        let (width, height) = grid.tile_size(req.col, req.row);
        if width == 0 || height == 0 {
            return Err(Error::TileOutOfRange);
        }
        let w = u16::try_from(width).map_err(|_| Error::TileTooLarge)?;
        let h = u16::try_from(height).map_err(|_| Error::TileTooLarge)?;

        // Shift the page so this tile's top-left corner lands at the origin.
        let offset = |index: u32| NUDGE - f64::from(index.saturating_mul(req.edge));
        let transform = Affine::translate((offset(req.col), offset(req.row)))
            * Affine::scale_non_uniform(grid.scale_x, grid.scale_y)
            * page.initial_transform(true).to_kurbo();

        // Every context starts a thread pool of its own, which takes about 0.5 ms. In
        // return, the number of threads can differ from tile to tile.
        let settings = vello_cpu::RenderSettings {
            num_threads: self.renderer.raster_threads_for(req.priority),
            ..Default::default()
        };
        let mut ctx = RenderContext::new_with(w, h, settings);
        hayro::render_into(
            page,
            &self.cache,
            &self.interpreter,
            &RenderSettings::default(),
            &mut ctx,
            transform,
        );
        ctx.flush();

        let mut rgba = vec![0; width as usize * height as usize * 4];
        let target = PixmapMut::new(w, h, &mut rgba).expect("the buffer has the size of the tile");
        ctx.render_with(
            target,
            &mut self.resources,
            RasterizerSettings {
                target_init: TargetInit::Clear(WHITE),
                ..Default::default()
            },
        );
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
            rgba,
        }))
    }
}

fn size(page: &Page<'_>) -> Size {
    let (width, height) = page.render_dimensions();
    Size { width, height }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use blatt_render::DEFAULT_TILE_EDGE;

    /// One A4 page with a black rectangle over the top-left quarter.
    fn a4_with_black_corner() -> Arc<[u8]> {
        a4("", BLACK_CORNER)
    }

    const BLACK_CORNER: &str = "0 0 0 rg 0 421 297.5 421 re f";

    /// One A4 page with `extra` entries, showing `content`; `/F` is Helvetica.
    fn a4(extra: &str, content: &str) -> Arc<[u8]> {
        one_page(&format!("/MediaBox [0 0 595 842] {extra}"), content)
    }

    /// The same with `entries` that also tell the size of the page.
    fn one_page(entries: &str, content: &str) -> Arc<[u8]> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            format!(
                "<< /Type /Page /Parent 2 0 R /Contents 4 0 R \
                 /Resources << /Font << /F 5 0 R >> >> {entries} >>"
            ),
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut pdf = String::from("%PDF-1.7\n");
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{body}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str(&format!(
            "xref\n0 {}\n0000000000 65535 f \n",
            objects.len() + 1
        ));
        for o in offsets {
            pdf.push_str(&format!("{o:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        ));
        Arc::from(pdf.into_bytes())
    }

    fn request(col: u32, row: u32) -> TileRequest {
        TileRequest {
            page: 0,
            scale: 1.0,
            edge: DEFAULT_TILE_EDGE,
            col,
            row,
            priority: Priority::Visible,
        }
    }

    fn pixel(tile: &Tile, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * tile.width + x) * 4) as usize;
        tile.rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn opens_and_reports_page_size() {
        let r = HayroRenderer::new();
        let doc = r.open(a4_with_black_corner()).unwrap();
        assert_eq!(r.page_count(&doc), 1);
        assert_eq!(
            r.page_size(&doc, 0).unwrap(),
            Size {
                width: 595.0,
                height: 842.0
            }
        );
        assert_eq!(
            r.page_size(&doc, 1).unwrap_err(),
            Error::PageOutOfRange { page: 1, count: 1 }
        );
    }

    #[test]
    fn tiles_land_at_the_right_place() {
        let r = HayroRenderer::new();
        let doc = r.open(a4_with_black_corner()).unwrap();
        let cancel = CancelToken::new();

        let top_left = r
            .render_tile(&doc, &request(0, 0), &cancel)
            .unwrap()
            .unwrap();
        assert_eq!((top_left.width, top_left.height), (256, 256));
        assert_eq!(pixel(&top_left, 10, 10), [0, 0, 0, 255]);

        // At scale 1 the rectangle ends at x = 297.5, inside tile column 1.
        let edge = r
            .render_tile(&doc, &request(1, 0), &cancel)
            .unwrap()
            .unwrap();
        assert_eq!(pixel(&edge, 10, 10), [0, 0, 0, 255]);
        assert_eq!(pixel(&edge, 100, 10), [255, 255, 255, 255]);

        let bottom_right = r
            .render_tile(&doc, &request(2, 3), &cancel)
            .unwrap()
            .unwrap();
        assert_eq!((bottom_right.width, bottom_right.height), (83, 74));
        assert_eq!(pixel(&bottom_right, 40, 40), [255, 255, 255, 255]);
    }

    /// Compares some tiles with the same pixels of the page rendered in one piece.
    fn assert_tiles_match_whole_page(data: Arc<[u8]>, scale: f32) {
        let r = HayroRenderer::new();
        let doc = r.open(data).unwrap();
        let cancel = CancelToken::new();
        let small = |col, row| TileRequest {
            scale,
            ..request(col, row)
        };
        let whole = TileRequest {
            edge: 4096,
            ..small(0, 0)
        };
        let page = r.render_tile(&doc, &whole, &cancel).unwrap().unwrap();
        let size = |points: f32| (points * scale).ceil() as u32;
        assert_eq!((page.width, page.height), (size(595.0), size(842.0)));

        for (col, row) in [(1, 0), (2, 3), (1, 1), (0, 1), (1, 2)] {
            let tile = r
                .render_tile(&doc, &small(col, row), &cancel)
                .unwrap()
                .unwrap();
            for y in 0..tile.height {
                for x in 0..tile.width {
                    let (px, py) = (col * DEFAULT_TILE_EDGE + x, row * DEFAULT_TILE_EDGE + y);
                    assert_eq!(
                        pixel(&tile, x, y),
                        pixel(&page, px, py),
                        "tile ({col},{row}) at ({x},{y}), scale {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn whole_page_matches_small_tiles() {
        for scale in [1.0, 1.13, 1.6666667] {
            assert_tiles_match_whole_page(a4_with_black_corner(), scale);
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
            assert_tiles_match_whole_page(a4("", &(content + "ET")), scale);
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
                .open(one_page(page, "0 g -999 -999 3000 3000 re f"))
                .unwrap();
            let size = r.page_size(&doc, 0).unwrap();
            let zooms = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
            let displays = [1.0, 1.25, 1.5, 2.0];
            let steps = zooms.iter().flat_map(|zoom| displays.map(|d| zoom * d));
            let fitted = (700..1500).step_by(35).map(|px| px as f32 / size.width);
            for scale in steps.chain(fitted) {
                let whole = TileRequest {
                    scale,
                    edge: 32_768,
                    ..request(0, 0)
                };
                let tile = r.render_tile(&doc, &whole, &CancelToken::new());
                let tile = tile.unwrap().unwrap();
                let (right, bottom) = (tile.width - 1, tile.height - 1);
                let across = (0..=right).flat_map(|x| [(x, 0), (x, bottom)]);
                let down = (0..=bottom).flat_map(|y| [(0, y), (right, y)]);
                for (x, y) in across.chain(down) {
                    assert_eq!(
                        pixel(&tile, x, y),
                        [0, 0, 0, 255],
                        "({x}, {y}) of {right} x {bottom}, {page} at {scale}"
                    );
                }
            }
        }
    }

    #[test]
    fn rotation_and_crop_box_apply() {
        let r = HayroRenderer::new();
        let tile = |extra: &str| {
            let doc = r.open(a4(extra, BLACK_CORNER)).unwrap();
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
        let doc = r.open(a4("", text)).unwrap();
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
        let a = single.render_tile(&single.open(a4_with_black_corner()).unwrap(), &req, &cancel);
        let b = multi.render_tile(&multi.open(a4_with_black_corner()).unwrap(), &req, &cancel);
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
        let doc = r.open(a4_with_black_corner()).unwrap();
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
        let r = HayroRenderer::new();
        let doc = r.open(a4_with_black_corner()).unwrap();

        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(
            r.render_tile(&doc, &request(0, 0), &cancel)
                .unwrap()
                .is_none()
        );

        let err = r
            .render_tile(&doc, &request(9, 9), &CancelToken::new())
            .unwrap_err();
        assert_eq!(err, Error::TileOutOfRange);
    }

    #[test]
    fn cancelling_while_a_tile_renders_drops_it() {
        let lines: String = (0..40_000)
            .map(|i| format!("{} 0 m {} 842 l S\n", i % 595, i * 7 % 595))
            .collect();
        let r = HayroRenderer::new();
        let doc = r.open(a4("", &lines)).unwrap();
        let req = request(0, 0);
        let start = Instant::now();
        assert!(
            r.render_tile(&doc, &req, &CancelToken::new())
                .unwrap()
                .is_some()
        );
        let took = start.elapsed();

        let cancel = CancelToken::new();
        let tile = thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(took / 4);
                cancel.cancel();
            });
            r.render_tile(&doc, &req, &cancel)
        });
        assert!(tile.unwrap().is_none());
        assert!(
            r.render_tile(&doc, &req, &CancelToken::new())
                .unwrap()
                .is_some(),
            "the document still renders"
        );
    }

    #[test]
    fn rejects_garbage() {
        let err = HayroRenderer::new()
            .open(Arc::from(&b"not a pdf"[..]))
            .unwrap_err();
        assert!(matches!(err, Error::Load(_)));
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
