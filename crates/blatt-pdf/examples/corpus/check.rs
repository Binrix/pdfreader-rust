//! Compares the pages of changed files with those of the originals.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use blatt_pdf::{
    Annotation, Changes, EditError, Markup, MarkupKind, Original, Page, PdfFile, Quad,
};
use blatt_render::{CancelToken, Priority, Renderer, Size, Tile, TileGrid, TileRequest};
use blatt_render_hayro::{HayroDoc, HayroRenderer};

use crate::{Result, in_parallel, name, read};

/// Where the highlight is, in shares of the page: left, top, right and bottom.
const AREA: [f32; 4] = [0.3, 0.4, 0.7, 0.5];
const COLOR: [u8; 3] = [255, 230, 51];
/// How many pixels around the edge of the highlight may change a little.
const EDGE: f32 = 2.0;
/// How much the renderer may round differently, out of 255, on a page that has to be blended.
pub const ROUNDING: u8 = 5;
/// Pages wider or higher than this many points are not drawn.
const LARGEST_PAGE: f32 = 6000.0;
/// Pages with fewer pixels than this in one direction are enlarged.
const SMALLEST_PICTURE: f32 = 300.0;
/// How much a file may grow when it is written anew.
const GROWTH: f64 = 1.10;

/// What has come out of a check.
#[derive(Debug, Clone, PartialEq)]
enum Outcome {
    Right,
    /// Right, but so would be a file without the change.
    Invisible,
    /// The file has been refused, for a good reason.
    Refused(EditError),
    Wrong(String),
}

impl Outcome {
    fn of(result: std::result::Result<(), Failure>) -> Self {
        match result {
            Ok(()) => Self::Right,
            Err(Failure::Invisible) => Self::Invisible,
            Err(Failure::Refused(e)) => Self::Refused(e),
            Err(Failure::Wrong(what)) => Self::Wrong(what),
        }
    }

    fn show(&self) -> String {
        match self {
            Self::Right => "ok".into(),
            Self::Invisible => "ok, invisible".into(),
            Self::Refused(e) => format!("{e:?}"),
            Self::Wrong(what) => format!("**{what}**"),
        }
    }
}

enum Failure {
    /// Strictly speaking none, but the comparison says nothing.
    Invisible,
    Refused(EditError),
    Wrong(String),
}

impl From<EditError> for Failure {
    fn from(e: EditError) -> Self {
        Self::Refused(e)
    }
}

fn wrong<T>(what: impl Into<String>) -> std::result::Result<T, Failure> {
    Err(Failure::Wrong(what.into()))
}

struct Row {
    name: String,
    size: usize,
    /// `None` if the file cannot be opened.
    pages: Option<usize>,
    /// In the order of [`CHECKS`].
    outcomes: Vec<Outcome>,
    /// Size of the file written anew without any changes.
    rewritten: Option<usize>,
}

const CHECKS: [&str; 6] = [
    "Highlight, appended",
    "Turn, appended",
    "Order, appended",
    "Rewritten",
    "Highlight, rewritten",
    "Order, rewritten",
];

pub fn run(files: &[PathBuf], is_broken: bool, out: Option<&Path>) -> Result<()> {
    if let Some(out) = out {
        fs::create_dir_all(out)?;
    }
    let rows = in_parallel(files, |path| check(path, is_broken, out));
    println!("| File | MB | Pages | {} | New size |", CHECKS.join(" | "));
    println!("|---|---:|---:|{}---:|", "---|".repeat(CHECKS.len()));
    let mut sums: BTreeMap<(usize, String), usize> = BTreeMap::new();
    let (mut before, mut after) = (0, 0);
    let mut grown = Vec::new();
    for row in rows {
        let row = row?;
        for (i, outcome) in row.outcomes.iter().enumerate() {
            let outcome = match outcome {
                Outcome::Wrong(_) => "WRONG".to_owned(),
                other => other.show(),
            };
            *sums.entry((i, outcome)).or_default() += 1;
        }
        let share = row.rewritten.map(|new| new as f64 / row.size as f64);
        if let Some(new) = row.rewritten {
            before += row.size;
            after += new;
        }
        if let Some(share) = share.filter(|share| *share > GROWTH) {
            grown.push(format!(
                "{} ({} bytes, {:.0} %)",
                row.name,
                row.size,
                share * 100.0
            ));
        }
        println!(
            "| {} | {:.2} | {} | {} | {} |",
            row.name,
            row.size as f64 / 1e6,
            row.pages.map_or("–".into(), |n| n.to_string()),
            row.outcomes
                .iter()
                .map(Outcome::show)
                .collect::<Vec<_>>()
                .join(" | "),
            share.map_or("–".into(), |share| format!("{:.0} %", share * 100.0)),
        );
    }
    println!();
    for ((i, outcome), count) in sums {
        println!("{}: {count} {outcome}", CHECKS[i]);
    }
    let (before, after) = (before as f64 / 1e6, after as f64 / 1e6);
    println!("Rewritten: {before:.2} MB have become {after:.2} MB");
    println!("Grown by more than 10 %: {}", grown.join(", "));
    Ok(())
}

fn check(path: &Path, is_broken: bool, out: Option<&Path>) -> std::io::Result<Row> {
    let file = read(path)?;
    let name = name(path);
    let size = file.data().len();
    let original = match Original::open(&file) {
        Ok(original) => original,
        Err(e) => {
            return Ok(Row {
                name,
                size,
                pages: None,
                outcomes: vec![Outcome::Refused(e); CHECKS.len()],
                rewritten: None,
            });
        }
    };
    let count = original.page_count();
    let renderer = HayroRenderer::new();
    let Ok(before) = renderer.open(&file) else {
        return Err(std::io::Error::other(format!(
            "{name}: only the writer opens it"
        )));
    };
    let save = |kind: &str, file: &Arc<[u8]>| match out {
        Some(out) => fs::write(out.join(format!("{kind}-{name}")), file),
        None => Ok(()),
    };
    let test = Test {
        original,
        renderer,
        before,
        is_broken,
    };

    let mut files = Vec::new();
    let mut keep = |kind, file: &Arc<[u8]>| files.push((kind, Arc::clone(file)));
    let appended = |changes: &Changes| test.original.append(changes);
    let rewritten = |changes: &Changes| test.original.rewrite(changes);
    // All pages the other way round, and without the first one if there are more.
    let mut order: Vec<usize> = (0..count).rev().collect();
    if count > 1 {
        order.pop();
    }
    let mut size_after = None;
    let checked = [
        test.highlight(appended, |file| keep("highlight", file)),
        test.turn(|file| keep("turn", file)),
        test.order(&order, appended, |file| keep("order", file)),
        test.rewrite(|file| {
            size_after = Some(file.len());
            keep("rewrite", file);
        }),
        test.highlight(rewritten, |file| keep("rewrite-highlight", file)),
        test.order(&order, rewritten, |file| keep("rewrite-order", file)),
    ];
    let outcomes = checked.map(Outcome::of).to_vec();
    for (kind, file) in files {
        save(kind, &file)?;
    }
    Ok(Row {
        name,
        size,
        pages: Some(count),
        outcomes,
        rewritten: size_after,
    })
}

struct Test {
    original: Original,
    renderer: HayroRenderer,
    before: HayroDoc,
    is_broken: bool,
}

type Checked = std::result::Result<(), Failure>;

impl Test {
    fn none(&self) -> Changes {
        Changes::none(self.original.page_count())
    }

    /// Opens a changed file, which has to have as many pages as `changes`.
    fn open(&self, changes: &Changes, file: &Arc<[u8]>) -> std::result::Result<HayroDoc, Failure> {
        self.original.check(changes, file)?;
        let file = self.original.file().with_data(Arc::clone(file));
        let doc = self.renderer.open(&file);
        doc.or_else(|e| wrong(e.to_string()))
    }

    /// Draws a page, or returns `None` if it is too large or cannot be drawn.
    fn draw(&self, doc: &HayroDoc, page: usize) -> Option<Tile> {
        let page = page as u32;
        picture(&self.renderer, doc, page, scale(self.size(doc, page)?))
    }

    fn size(&self, doc: &HayroDoc, page: u32) -> Option<Size> {
        self.renderer.page_size(doc, page).ok()
    }

    /// Marks the first page, and nothing but the marked area may change.
    fn highlight(
        &self,
        write: impl FnOnce(&Changes) -> std::result::Result<Arc<[u8]>, EditError>,
        keep: impl FnOnce(&Arc<[u8]>),
    ) -> Checked {
        let Some(size) = self.size(&self.before, 0) else {
            return wrong("no size");
        };
        let [x0, y0, x1, y1] = AREA;
        let area = |shift: f32| {
            let (left, right) = ((x0 + shift) * size.width, (x1 + shift) * size.width);
            Quad::upright(left, y0 * size.height, right, y1 * size.height)
        };
        let highlight = Markup::new(
            MarkupKind::Highlight,
            [area(if self.is_broken { 0.1 } else { 0.0 })],
            COLOR,
        );
        let mut changes = self.none();
        changes.pages[0].annotations = vec![Annotation::Markup(highlight)];
        let file = write(&changes)?;
        keep(&file);
        let after = self.open(&changes, &file)?;
        let (Some(old), Some(new)) = (self.draw(&self.before, 0), self.draw(&after, 0)) else {
            return wrong("no picture");
        };
        if (old.width, old.height) != (new.width, new.height) {
            return wrong("another size");
        }
        let ([left, top, right, bottom], scale) = (area(0.0).bounds(), scale(size));
        let (mut outside, mut inside, mut visible) = (0, 0, 0);
        let pixels = old
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(new.rgba.as_chunks::<4>().0);
        for (i, (from, to)) in pixels.enumerate() {
            let (x, y) = (i as u32 % old.width, i as u32 / old.width);
            let (x, y) = (x as f32, y as f32);
            // How far the pixel is inside, or outside if that is negative.
            let sides = [
                x - left * scale,
                y - top * scale,
                right * scale - x - 1.0,
                bottom * scale - y - 1.0,
            ];
            let depth = sides.into_iter().fold(f32::MAX, f32::min);
            if depth < -EDGE {
                outside += usize::from(!is_close(from, to));
            } else if depth > EDGE {
                let share = |c: usize| f32::from(from[c]) * f32::from(COLOR[c]) / 255.0;
                let want = [share(0), share(1), share(2), 255.0].map(|c| c.round() as u8);
                inside += usize::from(!is_close(&want, to));
                visible += usize::from(!is_close(&want, from));
            }
        }
        if outside + inside > 0 {
            return wrong(format!("{outside} pixels outside, {inside} inside"));
        }
        if visible == 0 {
            // Nothing can be multiplied with black.
            return Err(Failure::Invisible);
        }
        Ok(())
    }

    /// Turns the first page clockwise, which then has to look most like that.
    ///
    /// Letters are never exactly the same after a turn, so this only compares how similar the
    /// picture is to the old one in each direction.
    fn turn(&self, keep: impl FnOnce(&Arc<[u8]>)) -> Checked {
        let mut changes = self.none();
        changes.pages[0].quarter_turns = if self.is_broken { 3 } else { 1 };
        let file = self.original.append(&changes)?;
        keep(&file);
        let after = self.open(&changes, &file)?;
        let (Some(old), Some(new)) = (self.draw(&self.before, 0), self.draw(&after, 0)) else {
            return wrong("no picture");
        };
        let differences = [0, 1, 2, 3].map(|turns| difference(&old, turns, &new));
        let Some(expected) = differences[1] else {
            return wrong("another size");
        };
        let others = [0, 2, 3].map(|turns| differences[turns].unwrap_or(u64::MAX));
        let closest = others.into_iter().min().expect("three of them");
        match expected.cmp(&closest) {
            Ordering::Less => Ok(()),
            Ordering::Equal => Err(Failure::Invisible),
            Ordering::Greater => wrong("another direction"),
        }
    }

    /// Writes the pages in another `order`, and each has to look as before.
    fn order(
        &self,
        order: &[usize],
        write: impl FnOnce(&Changes) -> std::result::Result<Arc<[u8]>, EditError>,
        keep: impl FnOnce(&Arc<[u8]>),
    ) -> Checked {
        let shift = usize::from(self.is_broken);
        let count = self.original.page_count();
        let sources = order.iter().map(|page| (page + shift) % count);
        let changes = Changes {
            pages: sources.map(Page::new).collect(),
            ..Changes::default()
        };
        let file = write(&changes)?;
        keep(&file);
        self.compare(order, &self.open(&changes, &file)?)
    }

    /// Writes everything anew without changing anything.
    fn rewrite(&self, keep: impl FnOnce(&Arc<[u8]>)) -> Checked {
        let mut changes = self.none();
        if self.is_broken {
            changes
                .pages
                .iter_mut()
                .for_each(|page| page.quarter_turns = 1);
        }
        let file = self.original.rewrite(&changes)?;
        keep(&file);
        let order: Vec<usize> = (0..changes.pages.len()).collect();
        self.compare(&order, &self.open(&changes, &file)?)
    }

    /// Compares the first, the middle and the last page with the ones they come from.
    fn compare(&self, sources: &[usize], after: &HayroDoc) -> Checked {
        let last = sources.len() - 1;
        for page in [0, sources.len() / 2, last] {
            match (
                self.draw(&self.before, sources[page]),
                self.draw(after, page),
            ) {
                (Some(old), Some(new)) if old.rgba == new.rgba && old.width == new.width => {}
                (Some(_), Some(_)) => return wrong(format!("page {page} differs")),
                (None, None) => return wrong(format!("page {page} has no picture")),
                _ => return wrong(format!("page {page} is drawn in one file only")),
            }
        }
        Ok(())
    }
}

/// Compares the pages of a file with those of versions of it.
pub struct Pictures {
    test: Option<Test>,
}

impl Pictures {
    pub fn new(file: &PdfFile) -> Self {
        let renderer = HayroRenderer::new();
        let original = Original::open(file).ok();
        let before = renderer.open(file).ok();
        let test = original.zip(before).map(|(original, before)| Test {
            original,
            renderer,
            before,
            is_broken: false,
        });
        Self { test }
    }

    /// Tells what is wrong with `file`, which has the pages `sources`.
    pub fn differences(&self, sources: &[usize], file: &PdfFile) -> Option<String> {
        let test = self.test.as_ref()?;
        let Ok(after) = test.renderer.open(file) else {
            return Some("does not open".into());
        };
        match test.compare(sources, &after) {
            Err(Failure::Wrong(what)) => Some(what),
            _ => None,
        }
    }
}

/// Draws a page, or returns `None` if it is too large or cannot be drawn.
pub fn picture(renderer: &HayroRenderer, doc: &HayroDoc, page: u32, scale: f32) -> Option<Tile> {
    let size = renderer.page_size(doc, page).ok()?;
    if size.width > LARGEST_PAGE || size.height > LARGEST_PAGE {
        return None;
    }
    let request = TileRequest {
        page,
        scale,
        edge: TileGrid::whole_page(size, scale).edge,
        col: 0,
        row: 0,
        priority: Priority::Visible,
    };
    renderer
        .render_tile(doc, &request, &CancelToken::new())
        .ok()?
}

/// Returns the scale at which a page is large enough to compare it.
pub fn scale(page: Size) -> f32 {
    (SMALLEST_PICTURE / page.width.min(page.height))
        .max(1.0)
        .ceil()
}

/// Adds up how much `new` differs from `old` after some clockwise quarter turns, or returns
/// `None` if it has another size.
fn difference(old: &Tile, turns: u32, new: &Tile) -> Option<u64> {
    let (width, height) = (old.width, old.height);
    let size = if turns.is_multiple_of(2) {
        (width, height)
    } else {
        (height, width)
    };
    if size != (new.width, new.height) {
        return None;
    }
    let pixels = new.rgba.as_chunks::<4>().0.iter().enumerate();
    let differences = pixels.map(|(i, pixel)| {
        let (x, y) = (i as u32 % new.width, i as u32 / new.width);
        let (x, y) = match turns {
            0 => (x, y),
            1 => (y, height - 1 - x),
            2 => (width - 1 - x, height - 1 - y),
            _ => (width - 1 - y, x),
        };
        let place = ((y * width + x) * 4) as usize;
        let colors = old.rgba[place..place + 3].iter().zip(pixel);
        colors.map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>()
    });
    Some(differences.sum())
}

fn is_close(a: &[u8; 4], b: &[u8; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= ROUNDING)
}
