//! Renderer spike: measures how fast a backend opens and renders PDFs, and
//! how robustly it copes with broken ones.
//!
//! ```text
//! render-spike gen <dir>
//! render-spike run [--backend pdfium|hayro] [--raster-threads N] [--scale S] [--tile PX|page]
//!                  [--pages N] [--out DIR] [--pdfium DIR] [--isolate] [--timeout SECS]
//!                  <file-or-dir>...
//! render-spike diff [--out DIR] [--report FILE] [--sources TSV] <dir-a> <dir-b>
//! ```
//!
//! Build with `--release`; debug numbers are meaningless.

mod diff;
mod isolate;
mod synth;

use std::error::Error;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufWriter;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use blatt_render::{
    CancelToken, DEFAULT_TILE_EDGE, PdfFile, Priority, Renderer, Tile, TileGrid, TileRequest,
};
use blatt_render_hayro::HayroRenderer;
use blatt_render_pdfium::PdfiumRenderer;

use isolate::{Outcome, Status};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const USAGE: &str = "usage:
  render-spike gen <dir>
  render-spike run [--backend pdfium|hayro] [--raster-threads N] [--scale S] [--tile PX|page]
                   [--pages N] [--out DIR] [--pdfium DIR] [--isolate] [--timeout SECS]
                   <file-or-dir>...
  render-spike diff [--out DIR] [--report FILE] [--sources TSV] <dir-a> <dir-b>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("gen") if args.len() == 2 => synth::write_all(Path::new(&args[1])),
        Some("run") => Options::parse(&args[1..]).and_then(|o| run(&o)),
        Some("diff") => diff::Options::parse(&args[1..]).and_then(|o| diff::run(&o)),
        _ => Err(USAGE.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            if e.is::<BackendUnavailable>() {
                ExitCode::from(BackendUnavailable::EXIT_CODE)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

/// The backend itself could not be loaded, so nothing can be said about any file.
#[derive(Debug)]
struct BackendUnavailable(String);

impl BackendUnavailable {
    /// Tells the parent of an isolated run that the child did not crash on its file.
    const EXIT_CODE: u8 = 3;
}

impl std::fmt::Display for BackendUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot load the backend: {}", self.0)
    }
}

impl Error for BackendUnavailable {}

#[derive(Clone, Copy)]
enum TileEdge {
    Pixels(u32),
    WholePage,
}

impl std::fmt::Display for TileEdge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pixels(px) => write!(f, "{px} px"),
            Self::WholePage => f.write_str("whole page"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    Pdfium,
    Hayro,
}

struct Options {
    backend: Backend,
    raster_threads: u16,
    scale: f32,
    tile: TileEdge,
    pages: u32,
    out: PathBuf,
    pdfium: PathBuf,
    /// Renders every file in its own child process, so crashes and hangs are counted, not fatal.
    isolate: bool,
    timeout: Duration,
    /// Set in the child process that `--isolate` starts for one file.
    child: bool,
    inputs: Vec<PathBuf>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self> {
        let mut o = Self {
            backend: Backend::Pdfium,
            raster_threads: 0,
            // 1.5 is roughly 108 dpi: a typical on-screen zoom for a full-width A4 page.
            scale: 1.5,
            tile: TileEdge::Pixels(DEFAULT_TILE_EDGE),
            pages: 3,
            out: PathBuf::from("target/spike"),
            pdfium: std::env::var_os("BLATT_PDFIUM_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.pdfium")),
            isolate: false,
            timeout: Duration::from_secs(120),
            child: false,
            inputs: Vec::new(),
        };
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let mut value = || it.next().ok_or_else(|| format!("{arg} needs a value"));
            match arg.as_str() {
                "--backend" => {
                    o.backend = match value()?.as_str() {
                        "pdfium" => Backend::Pdfium,
                        "hayro" => Backend::Hayro,
                        other => return Err(format!("unknown backend {other}").into()),
                    }
                }
                "--raster-threads" => o.raster_threads = value()?.parse()?,
                "--scale" => o.scale = value()?.parse()?,
                "--tile" => {
                    o.tile = match value()?.as_str() {
                        "page" => TileEdge::WholePage,
                        px => TileEdge::Pixels(px.parse()?),
                    }
                }
                "--pages" => o.pages = value()?.parse()?,
                "--out" => o.out = PathBuf::from(value()?),
                "--pdfium" => o.pdfium = PathBuf::from(value()?),
                "--isolate" => o.isolate = true,
                "--timeout" => {
                    o.timeout = Duration::try_from_secs_f64(value()?.parse()?)
                        .map_err(|e| format!("--timeout: {e}"))?;
                }
                "--child" => o.child = true,
                option if option.starts_with("--") => return Err(unknown_option(option)),
                _ => o.inputs.push(PathBuf::from(arg)),
            }
        }
        if o.inputs.is_empty() {
            return Err(USAGE.into());
        }
        Ok(o)
    }

    /// Returns the arguments a child process needs to render one file like this run.
    fn child_args(&self) -> Vec<String> {
        vec![
            "run".into(),
            "--child".into(),
            "--backend".into(),
            match self.backend {
                Backend::Pdfium => "pdfium".into(),
                Backend::Hayro => "hayro".into(),
            },
            "--raster-threads".into(),
            self.raster_threads.to_string(),
            "--scale".into(),
            self.scale.to_string(),
            "--tile".into(),
            match self.tile {
                TileEdge::Pixels(px) => px.to_string(),
                TileEdge::WholePage => "page".into(),
            },
            "--pages".into(),
            self.pages.to_string(),
            "--out".into(),
            self.out.to_string_lossy().into_owned(),
            "--pdfium".into(),
            self.pdfium.to_string_lossy().into_owned(),
        ]
    }
}

/// Refuses what would otherwise count as the name of a file that does not exist.
fn unknown_option(option: &str) -> Box<dyn Error> {
    format!("unknown option {option}\n{USAGE}").into()
}

fn run(o: &Options) -> Result<()> {
    let files = collect_pdfs(&o.inputs)?;
    if files.is_empty() {
        return Err("no PDF files found".into());
    }
    fs::create_dir_all(&o.out)?;
    install_panic_recorder();

    if o.child {
        return with_backend(o, false, |r| {
            isolate::child_main(r, &files[0], o);
            Ok(())
        });
    }
    if o.isolate {
        return isolate::run_isolated(&files, o);
    }
    with_backend(o, true, |r| run_in_process(r, &files, o))
}

/// Constructs the chosen backend and hands it to `f`.
fn with_backend(
    o: &Options,
    verbose: bool,
    f: impl FnOnce(&dyn DynRenderer) -> Result<()>,
) -> Result<()> {
    match o.backend {
        Backend::Pdfium => {
            let t = Instant::now();
            let renderer = PdfiumRenderer::new(PdfiumRenderer::library_in(&o.pdfium))
                .map_err(|e| BackendUnavailable(e.to_string()))?;
            if verbose {
                println!("PDFium loaded in {:.1} ms", ms(t));
            }
            f(&renderer)
        }
        Backend::Hayro => {
            if verbose {
                println!("hayro, {} raster threads", o.raster_threads);
            }
            f(&HayroRenderer::with_raster_threads(o.raster_threads))
        }
    }
}

/// Object-safe view of a [`Renderer`], so the run loop is not generic twice over.
trait DynRenderer {
    fn measure(&self, path: &Path, o: &Options) -> Result<Row>;
}

impl<R: Renderer> DynRenderer for R {
    fn measure(&self, path: &Path, o: &Options) -> Result<Row> {
        measure(self, path, o)
    }
}

fn run_in_process(r: &dyn DynRenderer, files: &[PathBuf], o: &Options) -> Result<()> {
    println!("scale {}, tiles {}\n", o.scale, o.tile);
    let mut rows = Vec::new();
    let mut statuses = Vec::new();
    for path in files {
        let (row, status) = measure_guarded(r, path, o);
        if status.outcome != Outcome::Ok {
            eprintln!("{}: {} {}", status.name, status.outcome, status.message);
        }
        rows.extend(row);
        statuses.push(status);
    }
    finish(&rows, &statuses, o)
}

/// Measures one file and turns errors and panics into a [`Status`] instead of aborting the run.
fn measure_guarded(r: &dyn DynRenderer, path: &Path, o: &Options) -> (Option<Row>, Status) {
    take_recorded_panic();
    let name = file_name(path);
    let result = panic::catch_unwind(AssertUnwindSafe(|| r.measure(path, o)));
    // A panic on a backend worker thread surfaces here as an ordinary error,
    // so the recorder decides whether it was a panic.
    let panicked = take_recorded_panic();
    match (result, panicked) {
        (Ok(Ok(row)), None) => {
            let status = Status::from_row(&row);
            (Some(row), status)
        }
        (Ok(Ok(row)), Some(msg)) => {
            let status = Status::new(&name, Outcome::Panic, row.pages, msg);
            (Some(row), status)
        }
        (Ok(Err(e)), None) => (None, Status::new(&name, Outcome::Error, 0, e.to_string())),
        (_, Some(msg)) => (None, Status::new(&name, Outcome::Panic, 0, msg)),
        (Err(_), None) => (
            None,
            Status::new(&name, Outcome::Panic, 0, "panic without message".into()),
        ),
    }
}

fn finish(rows: &[Row], statuses: &[Status], o: &Options) -> Result<()> {
    let mut report = render_table(rows);
    report.push('\n');
    report.push_str(&isolate::render_statuses(statuses));
    println!("{report}");
    fs::write(o.out.join("results.md"), &report)?;
    isolate::write_statuses(&o.out.join("status.tsv"), statuses)?;
    println!(
        "page images, results.md and status.tsv in {}",
        o.out.display()
    );
    Ok(())
}

static LAST_PANIC: Mutex<Option<String>> = Mutex::new(None);

/// Records panic messages from any thread, so a panic inside a backend's
/// worker thread is reported as a panic and not as a lost worker.
fn install_panic_recorder() {
    panic::set_hook(Box::new(|info| {
        let msg = info.to_string().replace('\n', " ");
        eprintln!("{msg}");
        if let Ok(mut last) = LAST_PANIC.lock() {
            last.get_or_insert(msg);
        }
    }));
}

fn take_recorded_panic() -> Option<String> {
    LAST_PANIC.lock().ok().and_then(|mut last| last.take())
}

fn collect_pdfs(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let is_pdf = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    let mut files = Vec::new();
    for input in inputs {
        if input.is_dir() {
            let mut found: Vec<PathBuf> = fs::read_dir(input)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| is_pdf(p))
                .collect();
            found.sort();
            files.extend(found);
        } else {
            files.push(input.clone());
        }
    }
    Ok(files)
}

fn file_name(path: &Path) -> String {
    path.file_stem()
        .map_or_else(|| "?".into(), |s| s.to_string_lossy().into_owned())
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    name: String,
    kb: usize,
    pages: u32,
    blatt_open: Option<f64>,
    open: f64,
    first_page: f64,
    tiles: usize,
    tile_avg: f64,
    tile_max: f64,
    next_pages_avg: Option<f64>,
    /// One-based page number and render time of the slowest page after the first.
    slowest_page: Option<(u32, f64)>,
    deep_tile: Option<f64>,
    /// One-based page number and message of every page that failed after the first.
    page_errors: Vec<(u32, String)>,
}

fn measure<R: Renderer>(r: &R, path: &Path, o: &Options) -> Result<Row> {
    let bytes: Arc<[u8]> = fs::read(path)?.into();
    let name = file_name(path);

    let t = Instant::now();
    let blatt_open = blatt_pdf::Document::open(Arc::clone(&bytes))
        .ok()
        .map(|_| ms(t));

    let t = Instant::now();
    let doc = r.open(&PdfFile::new(Arc::clone(&bytes)))?;
    let open = ms(t);
    let pages = r.page_count(&doc);
    if pages == 0 {
        return Err("document has no pages".into());
    }

    let t = Instant::now();
    let (image, times) =
        render_page(r, &doc, 0, o.scale, o.tile).map_err(|e| format!("page 1: {e}"))?;
    let first_page = open + ms(t);
    image.write_png(&o.out.join(format!("{name}-p1.png")))?;

    // Later pages may fail on their own; that is recorded but does not hide
    // the pages that did render, which still count for the comparison.
    let mut page_errors = Vec::new();
    let mut next_times = Vec::new();
    let mut slowest: Option<(u32, f64)> = None;
    for page in 1..pages.min(o.pages.max(1)) {
        let t = Instant::now();
        match render_page(r, &doc, page, o.scale, o.tile) {
            Ok((image, _)) => {
                let took = ms(t);
                next_times.push(took);
                if slowest.is_none_or(|(_, max)| took > max) {
                    slowest = Some((page + 1, took));
                }
                image.write_png(&o.out.join(format!("{name}-p{}.png", page + 1)))?;
            }
            Err(e) => page_errors.push((page + 1, e.to_string())),
        }
    }
    let next_pages_avg =
        (!next_times.is_empty()).then(|| next_times.iter().sum::<f64>() / next_times.len() as f64);

    // A single tile from the middle of the document shows whether deep pages
    // cost more than early ones, which they should not with lazy loading.
    let mut deep_tile = None;
    if pages > 2 {
        let page = pages / 2;
        let t = Instant::now();
        let result = grid(r, &doc, page, o.scale, o.tile).and_then(|grid| {
            let req = TileRequest {
                page,
                scale: o.scale,
                edge: grid.edge,
                col: 0,
                row: 0,
                priority: Priority::Visible,
            };
            Ok(r.render_tile(&doc, &req, &CancelToken::new())?)
        });
        match result {
            Ok(_) => deep_tile = Some(ms(t)),
            Err(e) => page_errors.push((page + 1, e.to_string())),
        }
    }

    Ok(Row {
        name,
        kb: bytes.len() / 1024,
        pages,
        blatt_open,
        open,
        first_page,
        tiles: times.len(),
        tile_avg: times.iter().sum::<f64>() / times.len().max(1) as f64,
        tile_max: times.iter().copied().fold(0.0, f64::max),
        next_pages_avg,
        slowest_page: slowest,
        deep_tile,
        page_errors,
    })
}

fn grid<R: Renderer>(
    r: &R,
    doc: &R::Doc,
    page: u32,
    scale: f32,
    edge: TileEdge,
) -> Result<TileGrid> {
    let size = r.page_size(doc, page)?;
    Ok(match edge {
        TileEdge::Pixels(px) => TileGrid::with_edge(size, scale, px),
        TileEdge::WholePage => TileGrid::whole_page(size, scale),
    })
}

/// Renders every tile of `page` in reading order and stitches them into one image.
fn render_page<R: Renderer>(
    r: &R,
    doc: &R::Doc,
    page: u32,
    scale: f32,
    edge: TileEdge,
) -> Result<(Image, Vec<f64>)> {
    let grid = grid(r, doc, page, scale, edge)?;
    let mut image = Image::new(grid.width_px, grid.height_px);
    let mut times = Vec::with_capacity(grid.count() as usize);
    let cancel = CancelToken::new();
    for row in 0..grid.rows {
        for col in 0..grid.cols {
            let req = TileRequest {
                page,
                scale,
                edge: grid.edge,
                col,
                row,
                priority: Priority::Visible,
            };
            let t = Instant::now();
            let tile = r
                .render_tile(doc, &req, &cancel)?
                .ok_or("tile was cancelled without a cancel request")?;
            times.push(ms(t));
            image.blit(&tile);
        }
    }
    Ok((image, times))
}

struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Image {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; width as usize * height as usize * 4],
        }
    }

    fn blit(&mut self, tile: &Tile) {
        let row_bytes = tile.width as usize * 4;
        for y in 0..tile.height as usize {
            let dst_y = (tile.row * tile.edge) as usize + y;
            let dst = (dst_y * self.width as usize + (tile.col * tile.edge) as usize) * 4;
            let src = y * row_bytes;
            self.rgba[dst..dst + row_bytes].copy_from_slice(&tile.rgba[src..src + row_bytes]);
        }
    }

    fn write_png(&self, path: &Path) -> Result<()> {
        write_png(
            path,
            self.width,
            self.height,
            png::ColorType::Rgba,
            &self.rgba,
        )
    }
}

fn write_png(
    path: &Path,
    width: u32,
    height: u32,
    color: png::ColorType,
    data: &[u8],
) -> Result<()> {
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
    encoder.set_color(color);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(data)?;
    Ok(())
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn render_table(rows: &[Row]) -> String {
    let opt = |v: Option<f64>| v.map_or_else(|| "–".into(), |v| format!("{v:.1}"));
    let mut s = String::from(
        "| File | KB | Pages | blatt-pdf open | Backend open | First page | Tiles | Tile avg | Tile max | Next pages avg | Slowest page | Deep tile |\n\
         |---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    for r in rows {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {:.1} | {:.1} | {} | {:.1} | {:.1} | {} | {} | {} |",
            r.name,
            r.kb,
            r.pages,
            opt(r.blatt_open),
            r.open,
            r.first_page,
            r.tiles,
            r.tile_avg,
            r.tile_max,
            opt(r.next_pages_avg),
            r.slowest_page
                .map_or_else(|| "–".into(), |(p, t)| format!("p{p}: {t:.1}")),
            opt(r.deep_tile),
        );
    }
    s.push_str("\nAll times in ms. First page = backend open + all tiles of page 1.\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        Options::parse(&args)
    }

    #[test]
    fn misspelled_options_are_not_files() {
        let error = parse(&["--isolat", "a.pdf"]).err().unwrap().to_string();
        assert!(error.starts_with("unknown option --isolat"), "{error}");
        assert_eq!(parse(&["--isolate", "a.pdf"]).unwrap().inputs.len(), 1);

        let args = ["--reprot", "a", "b"].map(String::from);
        assert!(diff::Options::parse(&args[..2]).is_err());
        let error = diff::Options::parse(&args).err().unwrap().to_string();
        assert!(error.starts_with("unknown option --reprot"), "{error}");
    }

    #[test]
    fn impossible_timeouts_are_errors() {
        for timeout in ["-1", "inf", "NaN", "1e300"] {
            let error = parse(&["--timeout", timeout, "a.pdf"]).err().unwrap();
            assert!(error.to_string().starts_with("--timeout"), "{error}");
        }
        let o = parse(&["--timeout", "0.5", "a.pdf"]).unwrap();
        assert_eq!(o.timeout, Duration::from_millis(500));
    }
}
