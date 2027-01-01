//! Puts a note on a page of each file, and saves, opens, edits and deletes it. Nothing but the sign
//! of the note may ever look different, and nothing may be left of an old text.
//!
//! Next to the files goes a list for `tools/check-with-windows.ps1`: the page, and for each step
//! where the note is, in shares of the size of the page.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

use blatt_pdf::{Annotation, Changes, Edit, EditError, Note, Original, Revised};
use blatt_render::Size;
use hayro_syntax::Pdf;
use hayro_syntax::object::dict::keys::{ANNOTS, AP, N, SUBTYPE};
use hayro_syntax::object::{Array, Dict, Name, Object};

use crate::marks::{Failure, Test, lines, ours, reopen, says, write, wrong};
use crate::{Result, in_parallel, name, read};

/// What the note says at first, and then. Umlauts and others need Unicode.
const TEXTS: [&str; 2] = ["Secret\nzweite Zeile: Grüße, 漢字 🙂", "Something else"];
const COLORS: [[u8; 3]; 2] = [[255, 230, 51], [153, 235, 140]];
/// Where it is, in shares of the free space on the page.
const PLACES: [[f32; 2]; 2] = [[0.45, 0.4], [0.7, 0.62]];

#[derive(Default)]
struct Row {
    name: String,
    refused: Option<EditError>,
    problem: Option<String>,
    /// By how much pixels beside the note are rounded differently.
    rounded_by: u8,
    /// How many annotations of each kind have no picture of their own.
    undrawn: BTreeMap<String, usize>,
}

pub fn run(files: &[PathBuf], is_broken: bool, out: Option<&Path>) -> Result<()> {
    if let Some(out) = out {
        fs::create_dir_all(out)?;
    }
    let rows = in_parallel(files, |path| check(path, is_broken, out));
    let (mut right, mut wrong, mut rounded) = (0, 0, BTreeSet::new());
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    let mut undrawn: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for row in rows {
        let row = row?;
        for (kind, count) in row.undrawn {
            let sum = undrawn.entry(kind).or_default();
            *sum = (sum.0 + count, sum.1 + 1);
        }
        if let Some(e) = row.refused {
            *refused.entry(format!("{e:?}")).or_default() += 1;
            continue;
        }
        match row.problem {
            None => right += 1,
            Some(problem) => {
                wrong += 1;
                println!("{}: **{problem}**", row.name);
            }
        }
        if row.rounded_by > 0 {
            rounded.insert((row.rounded_by, row.name));
        }
    }
    println!("\nSet, edited, moved and deleted: {right} right, {wrong} wrong");
    println!(
        "Rounded differently beside the note: {} files",
        rounded.len()
    );
    for (why, count) in refused {
        println!("No note: {count} {why}");
    }
    for (kind, (count, files)) in undrawn {
        println!("Without a picture: {count} {kind} in {files} files");
    }
    Ok(())
}

fn check(path: &Path, is_broken: bool, out: Option<&Path>) -> io::Result<Row> {
    let source = read(path)?;
    let mut row = Row {
        name: name(path),
        undrawn: undrawn_kinds(&source),
        ..Row::default()
    };
    let original = match Original::open(&source) {
        Ok(original) => original,
        Err(e) => {
            row.refused = Some(e);
            return Ok(row);
        }
    };
    let (page, _) = lines(&source, original.page_count());
    let test = Test::new(&source, page);
    let keep = |step: &str, file: &Arc<[u8]>| {
        let to = out.map(|out| out.join(format!("note-{step}-{}", self::name(path))));
        to.map_or(Ok(()), |to| fs::write(to, file))
    };
    match go_through(&test, &original, is_broken, &mut row, keep) {
        Ok(()) => {}
        Err(Failure::Refused(e)) => row.refused = Some(e),
        Err(Failure::Wrong(what)) => row.problem = Some(what),
        Err(Failure::File(e)) => return Err(e),
    }
    if let Some(out) = out {
        let mut list = format!("{page}\n");
        let Size { width, height } = test.size;
        for (step, nth) in [("new", 0), ("edited", 1)] {
            let [left, top, right, bottom] = note(test.size, nth).bounds().unwrap_or_default();
            let (left, right) = (left / width, right / width);
            let (top, bottom) = (top / height, bottom / height);
            list += &format!("{step} {left} {top} {right} {bottom}\n");
        }
        fs::write(out.join(format!("{}.txt", row.name)), list)?;
    }
    Ok(row)
}

/// Returns the note before it is edited, or after that.
fn note(page: Size, nth: usize) -> Annotation {
    let [x, y] = PLACES[nth];
    let free = |side: f32| (side - Note::SIZE).max(0.0);
    let place = [x * free(page.width), y * free(page.height)];
    Annotation::Note(Note::new(place, COLORS[nth], TEXTS[nth]))
}

fn go_through(
    test: &Test,
    original: &Original,
    is_broken: bool,
    row: &mut Row,
    keep: impl Fn(&str, &Arc<[u8]>) -> io::Result<()>,
) -> std::result::Result<(), Failure> {
    let there = original.annotations(test.page);
    let [first, second] = [0, 1].map(|nth| note(test.size, nth));
    let mut compare = |file: &Original, note: Option<&Annotation>| {
        let layers = note.map(|note| note.layers(0)).unwrap_or_default();
        let rounded_by = test.compare(file.file(), &layers)?;
        row.rounded_by = row.rounded_by.max(rounded_by);
        match (note, rounded_by) {
            (None, 1..) => wrong("the page differs after the note is gone"),
            _ => Ok(()),
        }
    };
    let is_same = |read: &Annotation, written: &Annotation| {
        let bounds = |note: &Annotation| note.bounds().unwrap_or_default();
        let pairs = bounds(read).into_iter().zip(bounds(written));
        let is_there = pairs.into_iter().all(|(a, b)| (a - b).abs() < 0.02);
        is_there && (read.text(), read.color()) == (written.text(), written.color())
    };
    let secret: Vec<u8> = "Secret".encode_utf16().flat_map(u16::to_be_bytes).collect();

    let mut changes = Changes::none(original.page_count());
    let written = if is_broken {
        first.edited(&Edit::moved([3.0, 3.0]))
    } else {
        first.clone()
    };
    changes.pages[test.page].annotations = vec![written];
    let file = write(original, &changes)?;
    keep("new", &file)?;
    let saved = reopen(original, file)?;
    compare(&saved, Some(&first))?;
    let read = ours(&saved, test.page, &there)?;
    if !is_same(&read.annotation, &first) || !says(saved.file(), &secret) {
        return wrong("the file says something else about it");
    }

    let mut changes = Changes::none(original.page_count());
    let Annotation::Note(target) = &second else {
        unreachable!("it is a note");
    };
    let edit = Edit {
        color: Some(target.color),
        text: Some(Arc::clone(&target.text)),
        place: Some(target.place),
    };
    let revised = &mut changes.pages[test.page].revised;
    revised.insert(read.index, Revised::Edited(edit));
    if !saved.needs_rewrite(&changes) {
        return wrong("the old text stays in the file");
    }
    let file = write(&saved, &changes)?;
    keep("edited", &file)?;
    let saved = reopen(original, file)?;
    compare(&saved, Some(&second))?;
    let read = ours(&saved, test.page, &there)?;
    if !is_same(&read.annotation, &second) {
        return wrong("the file says something else about it after the edit");
    }
    if says(saved.file(), &secret) {
        return wrong("the old text is still there");
    }

    let mut changes = Changes::none(original.page_count());
    let revised = &mut changes.pages[test.page].revised;
    revised.insert(read.index, Revised::Deleted);
    let file = write(&saved, &changes)?;
    keep("deleted", &file)?;
    let saved = reopen(original, file)?;
    compare(&saved, None)?;
    if saved.annotations(test.page) != there || says(saved.file(), TEXTS[1].as_bytes()) {
        return wrong("something is left of it");
    }
    Ok(())
}

/// Counts the annotations of a file that have no picture of their own, by their kinds.
fn undrawn_kinds(file: &blatt_pdf::PdfFile) -> BTreeMap<String, usize> {
    let count = || {
        let data = Arc::new(Arc::clone(file.data()));
        let pdf = Pdf::new_with_password(data, file.password()).ok()?;
        let mut kinds = BTreeMap::new();
        for page in pdf.pages().iter() {
            let list = page.raw().get::<Array<'_>>(ANNOTS);
            for dict in list.iter().flat_map(|list| list.iter::<Dict<'_>>()) {
                let pictures = dict.get::<Dict<'_>>(AP);
                let picture = pictures.and_then(|pictures| pictures.get::<Object<'_>>(N));
                let kind = dict.get::<Name<'_>>(SUBTYPE).filter(|_| picture.is_none());
                if let Some(kind) = kind {
                    *kinds.entry(kind.as_str().to_owned()).or_default() += 1;
                }
            }
        }
        Some(kinds)
    };
    let counted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(count));
    counted.ok().flatten().unwrap_or_default()
}
