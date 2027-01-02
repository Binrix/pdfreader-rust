//! Deletes and moves pages, looks for what is left of the deleted ones, and whether everything
//! else still leads to the right place.
//!
//! What a page says is read with `blatt-text`, and everything in the new file is looked at, not
//! only what can be reached from a page. So this does not depend on what the writer knows about
//! the places where text can be.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

use blatt_pdf::{Changes, EditError, Original, Page};
use blatt_render::PdfFile;
use blatt_text::{Destination, Link, OutlineItem, Target, TextDocument};
use hayro_syntax::Pdf;
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, ObjRef, Object, Stream};

use crate::check::Pictures;
use crate::{Result, in_parallel, name, read};

/// This many words in a row are enough to recognize a text.
const PHRASE: usize = 4;
/// They have to have this many letters, also if a whole line has fewer words.
const SHORTEST: usize = 8;
/// Data shorter than this can be the same by chance.
const SMALLEST: usize = 24;

/// The content of a page and the drawings that it lists with their names, all of them as hashes.
type Streams = (HashSet<u64>, HashMap<u64, Vec<u8>>);

struct Row {
    name: String,
    /// Which pages went, and what is wrong with the result.
    results: Vec<(String, Vec<String>)>,
    refused: Option<EditError>,
}

pub fn run(files: &[PathBuf], is_broken: bool, out: Option<&Path>) -> Result<()> {
    if let Some(out) = out {
        fs::create_dir_all(out)?;
    }
    let rows = in_parallel(files, |path| check(path, is_broken, out));
    let (mut right, mut wrong) = (0, 0);
    let mut others: BTreeMap<String, usize> = BTreeMap::new();
    for row in rows {
        let Row {
            name,
            results,
            refused,
        } = row?;
        if let Some(e) = refused {
            *others.entry(format!("{e:?}")).or_default() += 1;
        } else if results.is_empty() {
            *others.entry("only one page".into()).or_default() += 1;
        } else if results.iter().all(|(_, problems)| problems.is_empty()) {
            right += 1;
            println!("{name}: ok, {} times", results.len());
        } else {
            wrong += 1;
            for (which, problems) in results.iter().filter(|(_, all)| !all.is_empty()) {
                println!("{name}, without {which}: **{}**", problems.join("; "));
            }
        }
    }
    println!("\nDeleted: {right} right, {wrong} wrong");
    for (why, count) in others {
        println!("Not deleted: {count} {why}");
    }
    Ok(())
}

fn check(path: &Path, is_broken: bool, out: Option<&Path>) -> io::Result<Row> {
    let source = read(path)?;
    let mut row = Row {
        name: name(path),
        results: Vec::new(),
        refused: None,
    };
    let original = match Original::open(&source) {
        Ok(original) => original,
        Err(e) => {
            row.refused = Some(e);
            return Ok(row);
        }
    };
    let count = original.page_count();
    if count < 2 {
        return Ok(row);
    }
    let texts = texts_of(&source);
    let streams = streams_of(&source);
    let labels = labels_of(&source);
    let pictures = Pictures::new(&source);
    let half: Vec<usize> = (0..count).step_by(2).collect();
    let all_but_one: Vec<usize> = (0..count).filter(|page| *page != count / 2).collect();
    for (which, deleted) in [
        ("the first page", vec![0]),
        ("the page in the middle", vec![count / 2]),
        ("the last page", vec![count - 1]),
        ("every other page", half),
        ("all but one page", all_but_one),
    ] {
        let kept: Vec<usize> = (0..count).filter(|page| !deleted.contains(page)).collect();
        let sources = if is_broken {
            (0..kept.len()).collect()
        } else {
            kept.clone()
        };
        let changes = Changes {
            pages: sources.into_iter().map(Page::new).collect(),
            ..Changes::default()
        };
        let file = match original.rewrite(&changes) {
            Ok(file) => source.with_data(file),
            Err(e) => {
                row.refused = Some(e);
                return Ok(row);
            }
        };
        if let Some(out) = out {
            let kind = which.replace(' ', "-");
            fs::write(out.join(format!("{kind}-{}", row.name)), file.data())?;
        }
        let mut problems = left_over(&file, &texts, &labels, &streams, &deleted, &kept);
        problems.extend(pictures.differences(&kept, &file));
        problems.extend(lost_ways(&source, &file, &kept));
        row.results.push((which.into(), problems));
    }
    // The other way round, as it is saved then.
    let kept: Vec<usize> = (0..count).rev().collect();
    let changes = Changes {
        pages: kept.iter().copied().map(Page::new).collect(),
        ..Changes::default()
    };
    let file = match original.needs_rewrite(&changes) {
        true => original.rewrite(&changes),
        false => original.append(&changes),
    };
    let sources: Vec<usize> = if is_broken {
        (0..count).collect()
    } else {
        kept
    };
    let problems = match file {
        Ok(file) => lost_ways(&source, &source.with_data(file), &sources)
            .into_iter()
            .collect(),
        Err(e) => vec![format!("{e:?}")],
    };
    row.results.push(("order".into(), problems));
    Ok(row)
}

/// Returns what each page says.
fn texts_of(file: &PdfFile) -> Vec<HashSet<u64>> {
    let Ok(doc) = TextDocument::open(file) else {
        return Vec::new();
    };
    let mut pages = Vec::new();
    doc.for_each_page_text(0..doc.page_count(), |_, text| {
        let text = text.map_or_else(|_| String::new(), |text| text.text());
        let lines = text.lines().map(words).filter(|line| line.len() < PHRASE);
        let mut said: HashSet<u64> = lines.filter_map(|line| recognized(&line)).collect();
        said.extend(words(&text).windows(PHRASE).filter_map(recognized));
        pages.push(said);
        ControlFlow::Continue(())
    });
    pages
}

/// Returns the words of a text, whatever is between them.
fn words(text: &str) -> Vec<String> {
    let words = text.split(|c: char| !c.is_alphanumeric());
    let words = words.filter(|word| !word.is_empty());
    words.map(str::to_lowercase).collect()
}

/// Returns the hash of a few words in a row, unless they have so few letters that they can be
/// anywhere.
fn recognized(words: &[String]) -> Option<u64> {
    let letters = words.iter().flat_map(|word| word.chars());
    let count = letters.filter(|c| c.is_alphabetic()).count();
    (count >= SHORTEST).then(|| hash(words.join(" ").as_bytes()))
}

/// Returns what the opened file says in other places about each page: the titles of bookmarks that
/// lead there, its annotations, and what the structure tells about pieces of it. If pages have
/// been kept, all of this is right to stay.
fn labels_of(file: &PdfFile) -> Vec<HashSet<String>> {
    fn titles(items: &[OutlineItem], out: &mut Vec<HashSet<String>>) {
        for item in items {
            if let Some(Target::Dest(dest)) = &item.target
                && let Some(page) = out.get_mut(dest.page)
            {
                page.insert(item.title.clone());
            }
            titles(&item.children, out);
        }
    }
    let (Some(pdf), Ok(doc)) = (parse(file), TextDocument::open(file)) else {
        return Vec::new();
    };
    let mut out = vec![HashSet::new(); doc.page_count()];
    titles(&doc.outline(), &mut out);
    let mut index = HashMap::new();
    for (i, page) in pdf.pages().iter().enumerate() {
        index.extend(page.raw().obj_id().map(|id| (ObjRef::from(id), i)));
        let annotations = page.raw().get::<Array<'_>>("Annots");
        for annotation in annotations.iter().flat_map(|all| all.iter::<Dict<'_>>()) {
            let mut add = |_: &str, text: &str| {
                out[i].insert(text.to_owned());
            };
            of_dict(&annotation, &mut add);
            if let Some(action) = annotation.get::<Dict<'_>>("A") {
                of_dict(&action, &mut add);
            }
        }
    }
    for object in pdf.objects() {
        let Object::Dict(element) = object else {
            continue;
        };
        let own = element.get_ref("Pg");
        let below = || element.get::<Dict<'_>>("K")?.get_ref("Pg");
        let first = || {
            element
                .get::<Array<'_>>("K")?
                .iter::<Dict<'_>>()
                .next()?
                .get_ref("Pg")
        };
        let page = own.or_else(below).or_else(first);
        if let Some(page) = page.and_then(|page| index.get(&page)) {
            of_dict(&element, &mut |_: &str, text: &str| {
                out[*page].insert(text.to_owned());
            });
        }
    }
    out
}

fn parse(file: &PdfFile) -> Option<Pdf> {
    let data = Arc::new(Arc::clone(file.data()));
    Pdf::new_with_password(data, file.password()).ok()
}

/// Returns the streams of each page.
fn streams_of(file: &PdfFile) -> Vec<Streams> {
    let Some(pdf) = parse(file) else {
        return Vec::new();
    };
    let mut pages = Vec::new();
    for page in pdf.pages().iter() {
        let mut contents = HashSet::new();
        let mut add = |object: Option<Object<'_>>| {
            if let Some(Object::Stream(stream)) = object
                && let Ok(data) = stream.decoded()
                && data.len() >= SMALLEST
            {
                contents.insert(hash(&data));
            }
        };
        match page.raw().get::<Object<'_>>("Contents") {
            Some(Object::Array(parts)) => {
                parts.iter::<Object<'_>>().for_each(|part| add(Some(part)))
            }
            other => add(other),
        }
        let list = &page.resources().x_objects;
        let forms = list.keys().filter_map(|name| {
            let form = list.get::<Stream<'_>>(name.as_ref())?;
            let data = Some(data_of(&form)).filter(|data| data.len() >= SMALLEST)?;
            Some((hash(&data), name.as_ref().to_vec()))
        });
        pages.push((contents, forms.collect()));
    }
    pages
}

/// Compares where links, bookmarks and names lead with the opened file, of which the new one has
/// the pages `kept`. The names and the words of these pages have to be the same as well.
fn lost_ways(before: &PdfFile, after: &PdfFile, kept: &[usize]) -> Vec<String> {
    let open = |file: &PdfFile| TextDocument::open(file).ok();
    let (Some(before), Some(after)) = (open(before), open(after)) else {
        return vec!["no text".into()];
    };
    let mut places = vec![None; before.page_count()];
    for (place, page) in kept.iter().enumerate() {
        places[*page] = Some(place);
    }
    // `None` for something that leads to a page that is not there any more.
    let moved = |target: &Target| match target {
        Target::Dest(dest) => Some(Target::Dest(Destination {
            page: places[dest.page]?,
            ..dest.clone()
        })),
        other => Some(other.clone()),
    };
    let mut problems = Vec::new();
    for (place, page) in kept.iter().enumerate() {
        let old = before.links(*page).unwrap_or_default().into_iter();
        let old = old.filter_map(|link| {
            Some(Link {
                target: moved(&link.target)?,
                areas: link.areas,
            })
        });
        if after.links(place).unwrap_or_default() != old.collect::<Vec<_>>() {
            problems.push(format!("the links of page {place}"));
            break;
        }
    }
    for place in [0, kept.len() / 2, kept.len() - 1] {
        let text = |doc: &TextDocument, page| doc.page_text(page).map(|text| text.text()).ok();
        if text(&after, place) != text(&before, kept[place]) {
            problems.push(format!("the text of page {place}"));
        }
    }
    let old = entries(&before.outline(), &moved);
    if entries(&after.outline(), &|target| Some(target.clone())) != old {
        problems.push("the outline".into());
    }
    let is_counted = |labels: &[String]| {
        let numbers = (1..=labels.len()).map(|number| number.to_string());
        labels.iter().cloned().eq(numbers)
    };
    let labels = |doc: &TextDocument| doc.page_labels().filter(|labels| !is_counted(labels));
    let old = labels(&before).map(|all| kept.iter().map(|page| all[*page].clone()).collect());
    let old = old.filter(|labels: &Vec<String>| !is_counted(labels));
    if labels(&after) != old {
        problems.push("the names of the pages".into());
    }
    problems
}

/// Returns the titles of an outline with the targets that `moved` returns. What leads nowhere and
/// has nothing below it any more is left out.
fn entries(
    items: &[OutlineItem],
    moved: &impl Fn(&Target) -> Option<Target>,
) -> Vec<(String, Option<Target>)> {
    let mut out = Vec::new();
    for item in items {
        let below = entries(&item.children, moved);
        let is_place = matches!(item.target, Some(Target::Dest(_)));
        let is_empty = !is_place && !item.children.is_empty() && below.is_empty();
        let target = item.target.as_ref().map(moved);
        if target != Some(None) && !is_empty {
            out.push((item.title.clone(), target.flatten()));
        }
        out.extend(below);
    }
    out
}

/// Returns the instructions of a drawing, or the pixels of a picture as they are packed: to unpack
/// all of them takes minutes.
fn data_of<'a>(stream: &Stream<'a>) -> Cow<'a, [u8]> {
    match stream.dict().contains_key("Width") {
        true => stream.raw_data(),
        false => stream.decoded().unwrap_or_default(),
    }
}

fn contains(data: &[u8], what: &[u8]) -> bool {
    data.windows(what.len()).any(|window| window == what)
}

fn hash(data: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    hasher.finish()
}

/// Returns what is still in `file` of the `deleted` pages and not on those that have been `kept`.
fn left_over(
    file: &PdfFile,
    texts: &[HashSet<u64>],
    labels: &[HashSet<String>],
    streams: &[Streams],
    deleted: &[usize],
    kept: &[usize],
) -> Vec<String> {
    let said = |pages: &[usize]| -> HashSet<u64> {
        let pages = pages.iter().filter_map(|page| texts.get(*page));
        pages.flatten().copied().collect()
    };
    let gone: HashSet<u64> = said(deleted).difference(&said(kept)).copied().collect();
    let contents = |pages: &[usize]| -> HashSet<u64> {
        let pages = pages.iter().filter_map(|page| streams.get(*page));
        pages
            .flat_map(|(contents, _)| contents.iter().copied())
            .collect()
    };
    let there = contents(kept);
    let gone_contents: HashSet<u64> = contents(deleted).difference(&there).copied().collect();
    let forms = |pages: &[usize]| -> HashMap<u64, HashSet<Vec<u8>>> {
        let pages = pages.iter().filter_map(|page| streams.get(*page));
        let mut out: HashMap<_, HashSet<_>> = HashMap::new();
        for (hash, name) in pages.flat_map(|(_, forms)| forms) {
            out.entry(*hash).or_default().insert(name.clone());
        }
        out
    };
    let (gone_forms, kept_forms) = (forms(deleted), forms(kept));

    let Some(pdf) = parse(file) else {
        return vec!["does not open".into()];
    };
    let xref = pdf.xref();
    // The title of the whole file can be the same as the heading of a page, and stays.
    let catalog = xref.get::<Dict<'_>>(xref.root_id()).unwrap_or_default();
    let about = catalog.get_ref("Metadata").map(|id| id.obj_number);
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut note = |place: &str, text: &str| {
        if kept
            .iter()
            .any(|page| labels.get(*page).is_some_and(|all| all.contains(text)))
        {
            return;
        }
        let words = words(text);
        let mut phrases: Vec<&[String]> = words.windows(PHRASE).collect();
        phrases.retain(|phrase| recognized(phrase).is_some_and(|hash| gone.contains(&hash)));
        if words.len() < PHRASE && recognized(&words).is_some_and(|hash| gone.contains(&hash)) {
            phrases.push(&words);
        }
        if !phrases.is_empty() {
            let found = found.entry(place.to_owned()).or_default();
            found.extend(phrases.into_iter().map(|phrase| phrase.join(" ")));
        }
    };
    let mut problems = Vec::new();
    // What pages draw, and what is drawn by something on them.
    let mut drawn = Vec::new();
    for content in pdf.pages().iter().filter_map(|page| page.page_stream()) {
        drawn.extend_from_slice(content);
        drawn.push(b' ');
    }
    for object in pdf.objects() {
        if let Object::Stream(form) = object
            && form.dict().get::<Name<'_>>("Subtype").as_deref() == Some(b"Form")
        {
            drawn.extend_from_slice(&form.decoded().unwrap_or_default());
            drawn.push(b' ');
        }
    }
    for object in pdf.objects() {
        if let Object::Stream(stream) = &object {
            let kind = stream.dict().get::<Name<'_>>("Type");
            let is_packed = kind.as_deref() == Some(b"ObjStm");
            // What is packed there comes by itself as well.
            if is_packed || Some(stream.obj_id().obj_number) == about {
                continue;
            }
            let data = data_of(stream);
            let hash = hash(&data);
            if gone_contents.contains(&hash) {
                problems.push("the content of a page".into());
            }
            let is_drawn = |name: &Vec<u8>| {
                let call = [b"/", &name[..], b" Do"].concat();
                drawn.windows(call.len()).any(|window| window == call)
            };
            // Many pages can have the same small drawing, each with another name for it.
            if let Some(names) = gone_forms.get(&hash)
                && !kept_forms
                    .get(&hash)
                    .is_some_and(|names| names.iter().any(is_drawn))
            {
                let names: Vec<_> = names
                    .iter()
                    .map(|name| String::from_utf8_lossy(name))
                    .collect();
                let names = names.join(" ");
                problems.push(format!("the drawing {names}, which nobody uses"));
            }
            // What the pages that are left say themselves is right. Fonts say who made them, and
            // the script that Adobe puts into its forms asks for the latest version.
            let is_known = data.starts_with(b"%!")
                || contains(&data, b"begincmap")
                || data.starts_with(b"if (typeof(this.ADBE)");
            let is_kept = there.contains(&hash) || kept_forms.contains_key(&hash);
            if !is_kept
                && !is_known
                && let Ok(text) = str::from_utf8(&data)
            {
                let start: String = text.chars().take(40).collect();
                note(&format!("a stream that begins with {start:?}"), text);
            }
        }
        strings(&object, "", &mut note);
    }
    problems.extend(found.into_iter().map(|(place, phrases)| {
        let some: Vec<_> = phrases.iter().take(4).cloned().collect();
        let some = some.join(", ");
        format!("{} phrases in {place}: {some}", phrases.len())
    }));
    problems
}

/// Notes all strings in an object, and the keys under which they are.
fn strings(object: &Object<'_>, key: &str, note: &mut impl FnMut(&str, &str)) {
    match object {
        Object::String(text) => {
            // What says when, by whom and with what the file has been made.
            const ABOUT: [&str; 6] = [
                "Title", "Author", "Subject", "Keywords", "Creator", "Producer",
            ];
            if !ABOUT.contains(&key.strip_prefix("info ").unwrap_or("")) {
                note(key, &decoded(text.as_bytes()));
            }
        }
        Object::Array(array) => {
            for item in array.raw_iter() {
                if let MaybeRef::NotRef(item) = item {
                    strings(&item, key, note);
                }
            }
        }
        Object::Dict(dict) => of_dict(dict, note),
        Object::Stream(stream) => of_dict(stream.dict(), note),
        _ => {}
    }
}

fn of_dict(dict: &Dict<'_>, note: &mut impl FnMut(&str, &str)) {
    // A signature has certificates, and a font the names of its letters.
    if dict.contains_key("ByteRange") || dict.contains_key("CharSet") {
        return;
    }
    let is_info = dict.contains_key("Producer") || dict.contains_key("CreationDate");
    for (key, value) in dict.entries() {
        if let MaybeRef::NotRef(value) = value {
            let key = String::from_utf8_lossy(key.as_ref()).into_owned();
            // Bookmarks have titles, too.
            let key = if is_info { format!("info {key}") } else { key };
            strings(&value, &key, note);
        }
    }
}

fn decoded(bytes: &[u8]) -> String {
    match bytes.strip_prefix(b"\xFE\xFF") {
        Some(rest) => {
            let units = rest.as_chunks::<2>().0.iter();
            let units: Vec<u16> = units.map(|unit| u16::from_be_bytes(*unit)).collect();
            String::from_utf16_lossy(&units)
        }
        None => bytes.iter().map(|byte| char::from(*byte)).collect(),
    }
}
