//! Marks text in every way, and saves, opens, recolors and deletes the markings. Nothing but the
//! marked area may ever look different, and at last nothing may be left of them. Markings that a
//! file already has are deleted as well.
//!
//! Next to the files goes a list for `tools/check-with-windows.ps1`: the page, and in shares of its
//! size the corners of everything that is colored.

use std::collections::{BTreeMap, HashSet};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

use blatt_pdf::{
    Annotation, Changes, Edit, EditError, Existing, Layer, Markup, MarkupKind, Original, PdfFile,
    Quad, Revised,
};
use blatt_render::{Renderer, Size, Tile};
use blatt_render_hayro::{HayroDoc, HayroRenderer};
use blatt_text::{SelectableText, TextDocument};
use hayro_syntax::Pdf;
use hayro_syntax::object::Object;

use crate::check::{ROUNDING, picture, scale};
use crate::{Result, in_parallel, name, read};

/// A page with text is looked for among this many.
const PAGES: usize = 10;
/// How many lines are marked at most.
const LINES: usize = 4;
/// Lines below text are only a few pixels high at this scale.
const LEAST_SCALE: f32 = 2.0;
/// How many pixels around an edge may be colored in part.
const EDGE: f32 = 1.5;
/// The colors of a marking before and after it is changed.
const COLORS: [[u8; 3]; 2] = [[255, 230, 51], [140, 235, 140]];
const KINDS: [(MarkupKind, &str); 4] = [
    (MarkupKind::Highlight, "highlight"),
    (MarkupKind::Underline, "underline"),
    (MarkupKind::StrikeOut, "strikeout"),
    (MarkupKind::Squiggly, "squiggly"),
];

#[derive(Default)]
struct Row {
    name: String,
    refused: Option<EditError>,
    /// The lines of text that are marked: how many, and whether any of them is tilted.
    lines: usize,
    is_tilted: bool,
    problems: Vec<String>,
    /// With which kinds of markings pixels beside them are rounded differently, and by how much at
    /// most.
    rounded: HashSet<MarkupKind>,
    rounded_by: u8,
    /// How many markings the file had already, those without a picture, and the kinds of both.
    existing: usize,
    undrawn: usize,
    commented: usize,
}

pub fn run(files: &[PathBuf], is_broken: bool, out: Option<&Path>) -> Result<()> {
    if let Some(out) = out {
        fs::create_dir_all(out)?;
    }
    let rows = in_parallel(files, |path| check(path, is_broken, out));
    let (mut right, mut wrong, mut sum) = (0, 0, Row::default());
    let mut others: BTreeMap<String, usize> = BTreeMap::new();
    let (mut without_text, mut tilted) = (0, 0);
    let mut rounded = KINDS.map(|_| 0);
    for row in rows {
        let row = row?;
        if let Some(e) = row.refused {
            *others.entry(format!("{e:?}")).or_default() += 1;
            continue;
        }
        if row.problems.is_empty() {
            right += 1;
        } else {
            wrong += 1;
            println!("{}: **{}**", row.name, row.problems.join("; "));
        }
        if row.existing > 0 {
            println!(
                "{}: had {} markings, {} without a picture, {} with a comment",
                row.name, row.existing, row.undrawn, row.commented
            );
        }
        without_text += usize::from(row.lines == 0);
        tilted += usize::from(row.is_tilted);
        for ((kind, _), count) in KINDS.iter().zip(&mut rounded) {
            *count += usize::from(row.rounded.contains(kind));
        }
        sum.rounded_by = sum.rounded_by.max(row.rounded_by);
    }
    println!("\nMarked, recolored and deleted: {right} right, {wrong} wrong");
    println!("Of these {without_text} without text and {tilted} with tilted text");
    for ((_, name), count) in KINDS.iter().zip(rounded) {
        println!("Rounded differently beside a {name}: {count} files");
    }
    println!("That is by up to {} of 255", sum.rounded_by);
    for (why, count) in others {
        println!("Not marked: {count} {why}");
    }
    Ok(())
}

fn check(path: &Path, is_broken: bool, out: Option<&Path>) -> io::Result<Row> {
    let source = read(path)?;
    let mut row = Row {
        name: name(path),
        ..Row::default()
    };
    let original = match Original::open(&source) {
        Ok(original) => original,
        Err(e) => {
            row.refused = Some(e);
            return Ok(row);
        }
    };
    let (page, mut areas) = lines(&source, original.page_count());
    row.lines = areas.len();
    row.is_tilted = areas.iter().any(|area| {
        let [[x0, y0], [x1, y1], ..] = area.0;
        (x0 - x1).abs() > 0.5 && (y0 - y1).abs() > 0.5
    });
    let test = Test::new(&source, page);
    if areas.is_empty() {
        let Size { width, height } = test.size;
        areas = vec![Quad::upright(
            0.3 * width,
            0.4 * height,
            0.7 * width,
            0.42 * height,
        )];
    }
    let mut shapes = format!("{page}\n");
    for (kind, name) in KINDS {
        let markup = Markup::new(kind, areas.clone(), COLORS[0]);
        for shape in markup.shapes() {
            let Size { width, height } = test.size;
            let shares = shape
                .0
                .map(|[x, y]| format!("{} {}", x / width, y / height));
            shapes += &format!("{name} {}\n", shares.join(" "));
        }
        let keep = |step: &str, file: &Arc<[u8]>| {
            let to = out.map(|out| out.join(format!("{name}-{step}-{}", self::name(path))));
            to.map_or(Ok(()), |to| fs::write(to, file))
        };
        match test.go_through(&original, &markup, is_broken, &mut row, keep) {
            Ok(()) => {}
            Err(Failure::Refused(e)) => {
                row.refused = Some(e);
                return Ok(row);
            }
            Err(Failure::Wrong(what)) => row.problems.push(format!("{name}: {what}")),
            Err(Failure::File(e)) => return Err(e),
        }
    }
    if let Some(out) = out {
        fs::write(out.join(format!("{}.txt", row.name)), shapes)?;
    }
    others(&original, &mut row);
    Ok(row)
}

/// Finds some lines of text in the middle of a page.
pub fn lines(source: &PdfFile, count: usize) -> (usize, Vec<Quad>) {
    let mut found = (0, Vec::new());
    let Ok(doc) = TextDocument::open(source) else {
        return found;
    };
    doc.for_each_page_text(0..count.min(PAGES), |page, text| {
        let text = SelectableText::new(text.unwrap_or_default());
        let lines = text.page().lines.len();
        let start = (lines / 2).saturating_sub(LINES / 2);
        let chosen = text.page().lines.iter().skip(start).take(LINES);
        let mut words = chosen.flat_map(|line| line.words.clone());
        let Some(first) = words.next() else {
            return ControlFlow::Continue(());
        };
        let words = &text.page().words;
        let last = lines.min(start + LINES) - 1;
        let last = text.page().lines[last].words.end - 1;
        // Not from the start of a line, to see that only a part of it is marked.
        let start = words[first].chars.start + 1;
        let quads = text.quads(start..words[last].chars.end);
        let quads = quads
            .iter()
            .map(|corners| Quad(corners.map(|p| [p.x, p.y])));
        let size = (text.page().width, text.page().height);
        // Text beside the page cannot be seen, and neither can its marking.
        let is_seen = |quad: &Quad| {
            let [x0, y0, x1, y1] = quad.bounds();
            x0 >= 0.0 && y0 >= 0.0 && x1 <= size.0 && y1 <= size.1 && x1 - x0 > 1.0
        };
        let quads: Vec<Quad> = quads.filter(is_seen).collect();
        if quads.is_empty() {
            return ControlFlow::Continue(());
        }
        found = (page, quads);
        ControlFlow::Break(())
    });
    found
}

pub enum Failure {
    Refused(EditError),
    Wrong(String),
    File(io::Error),
}

impl From<EditError> for Failure {
    fn from(e: EditError) -> Self {
        Self::Refused(e)
    }
}

impl From<io::Error> for Failure {
    fn from(e: io::Error) -> Self {
        Self::File(e)
    }
}

pub fn wrong<T>(what: impl Into<String>) -> std::result::Result<T, Failure> {
    Err(Failure::Wrong(what.into()))
}

pub struct Test {
    renderer: HayroRenderer,
    pub page: usize,
    pub size: Size,
    scale: f32,
    /// The page before anything has been marked.
    before: Option<Tile>,
}

impl Test {
    pub fn new(source: &PdfFile, page: usize) -> Self {
        let renderer = HayroRenderer::new();
        let doc = renderer.open(source).ok();
        let size = doc
            .as_ref()
            .and_then(|doc| renderer.page_size(doc, page as u32).ok());
        let size = size.unwrap_or(Size {
            width: 595.0,
            height: 842.0,
        });
        let scale = scale(size).max(LEAST_SCALE);
        let before = doc.and_then(|doc| picture(&renderer, &doc, page as u32, scale));
        Self {
            renderer,
            page,
            size,
            scale,
            before,
        }
    }

    /// Marks text, and then opens what has been written once more for each of the next steps.
    fn go_through(
        &self,
        original: &Original,
        markup: &Markup,
        is_broken: bool,
        row: &mut Row,
        keep: impl Fn(&str, &Arc<[u8]>) -> io::Result<()>,
    ) -> std::result::Result<(), Failure> {
        let there = original.annotations(self.page);
        let mut written = markup.clone();
        if is_broken {
            let move_down = |quad: &Quad| Quad(quad.0.map(|[x, y]| [x, y + 15.0]));
            written.areas = markup.areas.iter().map(move_down).collect();
        }
        let mut changes = Changes::none(original.page_count());
        changes.pages[self.page].annotations = vec![Annotation::Markup(written)];
        let file = write(original, &changes)?;
        keep("new", &file)?;
        let saved = reopen(original, file)?;
        self.compare_marking(saved.file(), Some(markup), row)?;
        let ours = ours(&saved, self.page, &there)?;
        let Annotation::Markup(read) = &ours.annotation else {
            return wrong("another annotation");
        };
        let corners = |areas: &[Quad]| -> Vec<f32> {
            let corners = areas.iter().flat_map(|area| area.0);
            corners.flatten().collect()
        };
        let (read_at, marked_at) = (corners(&read.areas), corners(&markup.areas));
        let mut pairs = read_at.iter().zip(&marked_at);
        let is_same = read_at.len() == marked_at.len() && pairs.all(|(a, b)| (a - b).abs() < 0.02);
        if (read.kind, read.color) != (markup.kind, markup.color) || !is_same {
            return wrong("the file says something else about it");
        }

        let mut changes = Changes::none(original.page_count());
        let recolored = Revised::Edited(Edit::recolored(COLORS[1]));
        changes.pages[self.page]
            .revised
            .insert(ours.index, recolored);
        let file = write(&saved, &changes)?;
        keep("recolored", &file)?;
        let saved = reopen(original, file)?;
        let markup = Markup {
            color: COLORS[1],
            ..markup.clone()
        };
        self.compare_marking(saved.file(), Some(&markup), row)?;

        let ours = self::ours(&saved, self.page, &there)?;
        let mut changes = Changes::none(original.page_count());
        changes.pages[self.page]
            .revised
            .insert(ours.index, Revised::Deleted);
        if !saved.needs_rewrite(&changes) {
            return wrong("deleting leaves it in the file");
        }
        let file = write(&saved, &changes)?;
        keep("deleted", &file)?;
        let saved = reopen(original, file)?;
        self.compare_marking(saved.file(), None, row)?;
        if saved.annotations(self.page) != there {
            return wrong("other markings than before");
        }
        // What draws the marking is the only thing that says this.
        let color = COLORS[1].map(|share| format!("{:.3}", f64::from(share) / 255.0));
        let color = color.map(|share| share.trim_end_matches('0').to_owned());
        if says(
            saved.file(),
            format!("{} {} {} rg", color[0], color[1], color[2]).as_bytes(),
        ) {
            return wrong("something is left of it");
        }
        Ok(())
    }

    /// Compares the page with how it looked before. Only what the `layers` color may be different.
    /// Returns by how much other pixels are rounded differently, at most.
    pub fn compare(&self, file: &PdfFile, layers: &[Layer]) -> std::result::Result<u8, Failure> {
        let doc: HayroDoc = match self.renderer.open(file) {
            Ok(doc) => doc,
            Err(e) => return wrong(e.to_string()),
        };
        let after = picture(&self.renderer, &doc, self.page as u32, self.scale);
        let (Some(old), Some(new)) = (&self.before, after) else {
            return if self.before.is_none() {
                Ok(0)
            } else {
                wrong("no picture")
            };
        };
        if (old.width, old.height) != (new.width, new.height) {
            return wrong("another size");
        }
        let scale = [
            old.width as f32 / self.size.width,
            old.height as f32 / self.size.height,
        ];
        let bounds =
            |layer: &Layer| -> Vec<[f32; 4]> { layer.shapes.iter().map(Quad::bounds).collect() };
        let bounds: Vec<Vec<[f32; 4]>> = layers.iter().map(bounds).collect();
        // Which of the layers a point is in, as a bit for each of them.
        let layers_at = |x: f32, y: f32| -> u32 {
            let layers = layers.iter().zip(&bounds).zip(0..);
            let here = layers.filter(|((layer, bounds), _)| {
                let mut shapes = layer.shapes.iter().zip(*bounds);
                shapes.any(|(shape, [x0, y0, x1, y1])| {
                    (*x0..=*x1).contains(&x) && (*y0..=*y1).contains(&y) && shape.contains(x, y)
                })
            });
            here.map(|(_, nth)| 1 << nth).sum()
        };
        let (mut outside, mut inside, mut rounded_by) = (0, 0, 0);
        let old_pixels = old.rgba.as_chunks::<4>().0;
        for (i, (from, to)) in old_pixels
            .iter()
            .zip(new.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            let (x, y) = (i as u32 % old.width, i as u32 / old.width);
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let at = |dx: f32, dy: f32| layers_at((x + dx) / scale[0], (y + dy) / scale[1]);
            let here = at(0.0, 0.0);
            let mut want = from.map(f32::from);
            for (layer, _) in layers
                .iter()
                .zip(0..)
                .filter(|(_, nth)| here & 1 << nth != 0)
            {
                for (want, color) in want.iter_mut().zip(layer.color.map(f32::from)) {
                    *want = if layer.is_tint {
                        *want * color / 255.0
                    } else {
                        color
                    };
                }
            }
            let want = want.map(|share| share.round() as u8);
            let differences = want.iter().zip(to).map(|(a, b)| a.abs_diff(*b));
            let difference = differences.max().unwrap_or(0);
            if difference == 0 {
                continue;
            }
            let near = |distance: f32| {
                let around = [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, -1.0)];
                around.iter().any(|(x, y)| {
                    let (x, y) = (x * distance, y * distance);
                    at(x, y) != here || at(-x, -y) != here
                })
            };
            // In small steps, because lines can be thinner than a pixel.
            if (1..=6).any(|step| near(EDGE / 6.0 * step as f32)) {
                continue;
            }
            if difference > ROUNDING {
                *if here != 0 { &mut inside } else { &mut outside } += 1;
            } else if here == 0 {
                rounded_by = rounded_by.max(difference);
            }
        }
        match (outside, inside) {
            (0, 0) => Ok(rounded_by),
            _ => wrong(format!("{outside} pixels outside, {inside} inside")),
        }
    }

    /// Does the same for a marking, or after it is gone, and notes what is rounded.
    fn compare_marking(
        &self,
        file: &PdfFile,
        markup: Option<&Markup>,
        row: &mut Row,
    ) -> std::result::Result<(), Failure> {
        let layers = markup.map(|markup| Annotation::Markup(markup.clone()).layers(0));
        let rounded_by = self.compare(file, &layers.unwrap_or_default())?;
        if rounded_by == 0 {
            return Ok(());
        }
        let Some(markup) = markup else {
            return wrong("the page differs after the marking is gone");
        };
        row.rounded.insert(markup.kind);
        row.rounded_by = row.rounded_by.max(rounded_by);
        Ok(())
    }
}

/// Writes changes the way they are saved.
pub fn write(original: &Original, changes: &Changes) -> std::result::Result<Arc<[u8]>, EditError> {
    if original.needs_rewrite(changes) {
        return original.rewrite(changes);
    }
    let file = original.append(changes)?;
    original.check(changes, &file)?;
    Ok(file)
}

pub fn reopen(original: &Original, file: Arc<[u8]>) -> std::result::Result<Original, Failure> {
    let file = original.file().with_data(file);
    Original::open(&file).or_else(|e| wrong(format!("what was written: {e}")))
}

/// Returns the only marking or note that was not `there` before.
pub fn ours(
    saved: &Original,
    page: usize,
    there: &[Existing],
) -> std::result::Result<Existing, Failure> {
    let all = saved.annotations(page);
    match all.last() {
        Some(last) if all.len() == there.len() + 1 && all[..there.len()] == *there => {
            Ok(last.clone())
        }
        _ => wrong("the file has other annotations"),
    }
}

/// Returns whether a stream or a string in the file says `text`.
pub fn says(file: &PdfFile, text: &[u8]) -> bool {
    fn is_in(object: &Object<'_>, text: &[u8]) -> bool {
        let contains = |data: &[u8]| data.windows(text.len()).any(|window| window == text);
        match object {
            Object::Stream(stream) if !stream.dict().contains_key("Width") => {
                contains(&stream.decoded().unwrap_or_default())
            }
            Object::Dict(dict) => dict.entries().any(|(_, value)| match value {
                hayro_syntax::object::MaybeRef::NotRef(value) => is_in(&value, text),
                hayro_syntax::object::MaybeRef::Ref(_) => false,
            }),
            Object::Array(array) => array.raw_iter().any(|value| match value {
                hayro_syntax::object::MaybeRef::NotRef(value) => is_in(&value, text),
                hayro_syntax::object::MaybeRef::Ref(_) => false,
            }),
            Object::String(string) => contains(string.as_bytes()),
            _ => false,
        }
    }
    let data = Arc::new(Arc::clone(file.data()));
    let Ok(pdf) = Pdf::new_with_password(data, file.password()) else {
        return false;
    };
    let mut objects = pdf.objects().into_iter();
    objects.any(|object| is_in(&object, text))
}

/// Deletes all markings that a file already has.
fn others(original: &Original, row: &mut Row) {
    let mut changes = Changes::none(original.page_count());
    let mut comments = Vec::new();
    for (page, change) in changes.pages.iter_mut().enumerate() {
        for existing in original.annotations(page) {
            row.existing += 1;
            row.undrawn += usize::from(!existing.is_drawn);
            let old = comments.len();
            comments.extend(existing.comments().map(str::to_owned));
            row.commented += usize::from(comments.len() > old);
            change.revised.insert(existing.index, Revised::Deleted);
        }
    }
    if row.existing == 0 {
        return;
    }
    match write(original, &changes) {
        Ok(file) => {
            let file = original.file().with_data(file);
            let left = comments
                .iter()
                .filter(|text| text.is_ascii() && says(&file, text.as_bytes()));
            for text in left {
                row.problems.push(format!("still says {text:?}"));
            }
            let again = Original::open(&file).map(|new| {
                let pages = 0..new.page_count();
                pages.map(|page| new.annotations(page).len()).sum::<usize>()
            });
            if again != Ok(0) {
                row.problems.push(format!("markings left: {again:?}"));
            }
        }
        Err(e) => row
            .problems
            .push(format!("cannot delete all markings: {e}")),
    }
}
