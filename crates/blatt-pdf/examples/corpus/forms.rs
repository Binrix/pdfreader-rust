//! Fills in every field of every form, and saves, opens, changes and empties it. Nothing but the
//! fields may ever look different, and nothing may be left of an old value.
//!
//! Next to the files goes a list for `tools/check-with-windows.ps1`: for each step and field the page,
//! where the field is, and where there is something in it, in shares of the size of the page.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{fs, io};

use blatt_pdf::{
    Changes, EditError, Field, FieldId, FieldKind, FieldValue, Form, Original, PdfFile,
};
use blatt_render::{Renderer, Size, Tile};
use blatt_render_hayro::{HayroDoc, HayroRenderer};
use hayro_syntax::Pdf;
use hayro_syntax::object::Dict;
use hayro_syntax::object::dict::keys::PERMS;

use crate::check::{ROUNDING, picture, scale};
use crate::marks::{Failure, reopen, says, write, wrong};
use crate::{Result, in_parallel, name, read};

/// Letters are only a few pixels high at a smaller scale.
const LEAST_SCALE: f32 = 2.0;
/// How many pixels beside a field its border can color in part.
const EDGE: f32 = 1.0;
const WHITE: [u8; 4] = [255; 4];

type Checked<T> = std::result::Result<T, Failure>;
type Values = BTreeMap<FieldId, FieldValue>;

#[derive(Default)]
struct Row {
    name: String,
    refused: Option<EditError>,
    problem: Option<String>,
    /// What kinds of fields there are, and how many of each, with those that are locked.
    kinds: BTreeMap<&'static str, (usize, usize)>,
    notes: Vec<&'static str>,
    filled: usize,
    /// By how much pixels beside the fields are rounded differently.
    rounded_by: u8,
}

pub fn run(files: &[PathBuf], is_broken: bool, out: Option<&Path>) -> Result<()> {
    if let Some(out) = out {
        fs::create_dir_all(out)?;
    }
    let rows = in_parallel(files, |path| check(path, is_broken, out));
    let (mut right, mut wrong, mut none, mut fields) = (0, 0, 0, 0);
    let mut refused: BTreeMap<String, usize> = BTreeMap::new();
    println!("| Form | Fields (locked) | Filled in | Notes | Problem |\n|---|---|---:|---|---|");
    for row in rows {
        let row = row?;
        if let Some(e) = row.refused {
            *refused.entry(format!("{e:?}")).or_default() += 1;
            continue;
        }
        if row.kinds.is_empty() && row.notes.is_empty() {
            none += 1;
            continue;
        }
        let kinds = row.kinds.iter();
        let kinds: Vec<String> = kinds
            .map(|(kind, (count, locked))| match locked {
                0 => format!("{count} {kind}"),
                locked => format!("{count} ({locked}) {kind}"),
            })
            .collect();
        let mut notes: Vec<String> = row.notes.iter().map(|note| (*note).into()).collect();
        if row.rounded_by > 0 {
            notes.push(format!("rounded by {}", row.rounded_by));
        }
        let problem = row.problem.as_deref().unwrap_or("");
        println!(
            "| {} | {} | {} | {} | {problem} |",
            row.name,
            kinds.join(", "),
            row.filled,
            notes.join(", ")
        );
        fields += row.filled;
        match row.problem {
            None => right += 1,
            Some(_) => wrong += 1,
        }
    }
    println!("\nFilled in, changed and emptied: {right} right, {wrong} wrong, {fields} fields");
    println!("Without a form: {none}");
    for (why, count) in refused {
        println!("Not looked at: {count} {why}");
    }
    Ok(())
}

fn kind_name(kind: &FieldKind) -> &'static str {
    match kind {
        FieldKind::Text { .. } => "text",
        FieldKind::CheckBox => "boxes",
        FieldKind::Radio { .. } => "radio",
        FieldKind::Combo { .. } => "combo",
        FieldKind::List { .. } => "lists",
        FieldKind::PushButton => "push buttons",
        _ => "signatures",
    }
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
    let form = original.form();
    for field in &form.fields {
        let (count, locked) = row.kinds.entry(kind_name(&field.kind)).or_default();
        *count += 1;
        *locked += usize::from(field.is_locked);
    }
    row.notes.extend(form.has_xfa.then_some("XFA"));
    row.notes
        .extend(form.is_only_xfa().then_some("nothing else"));
    row.notes.extend(form.calculates.then_some("calculates"));
    row.notes
        .extend(has_seal(&original).then_some("seal of Adobe"));
    let undrawn = form.undrawn().next();
    row.notes.extend(undrawn.map(|_| "lacks pictures"));
    let mut written = Vec::new();
    let mut keep = |step: &'static str, file: &PdfFile| {
        let Some(out) = out else { return Ok(()) };
        written.push((step, file.clone()));
        fs::write(out.join(format!("form-{step}-{}", name(path))), file.data())
    };
    if form.is_fillable() {
        let test = Test::new(&original);
        match go_through(&test, &original, is_broken, &mut row, &mut keep) {
            Ok(()) => {}
            Err(Failure::Refused(e)) => row.problem = Some(format!("refused: {e}")),
            Err(Failure::Wrong(what)) => row.problem = Some(what),
            Err(Failure::File(e)) => return Err(e),
        }
        if let Some(out) = out {
            fs::write(
                out.join(format!("{}.txt", row.name)),
                test.describe(&written),
            )?;
        }
    }
    Ok(row)
}

fn has_seal(original: &Original) -> bool {
    let data = Arc::new(Arc::clone(original.file().data()));
    let Ok(pdf) = Pdf::new_with_password(data, original.file().password()) else {
        return false;
    };
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id());
    let permissions = catalog.and_then(|catalog| catalog.get::<Dict<'_>>(PERMS));
    permissions.is_some_and(|p| p.contains_key(b"UR3") || p.contains_key(b"UR"))
}

/// Returns what is written into a field of text: something that is nowhere else, as long as there is
/// room for it.
fn words(form: &Form, id: FieldId, round: usize) -> String {
    let prefix = ["Zq", "Xw"][round];
    let field = form.field(id);
    let most = match field.map(|field| &field.kind) {
        Some(FieldKind::Text { max_len, .. }) => max_len.map_or(usize::MAX, |most| most as usize),
        _ => usize::MAX,
    };
    let text = match field.map(|field| &field.kind) {
        Some(FieldKind::Text {
            is_multiline: true, ..
        }) => format!("{prefix}{id} Größe\nand a second line"),
        _ => format!("{prefix}{id} ä€"),
    };
    text.chars().take(most).collect()
}

/// Returns a value for a field that is not in it, one of two.
fn value(form: &Form, id: FieldId, field: &Field, round: usize) -> FieldValue {
    let widgets = field.widgets.len();
    let options = field.kind.options().len() as u32;
    let choose = |chosen: &[u32]| FieldValue::Options {
        chosen: chosen.into(),
        top: 0,
    };
    match &field.kind {
        FieldKind::CheckBox | FieldKind::Radio { .. } => match round {
            0 => field.switched_on(widgets - 1),
            _ if matches!(field.kind, FieldKind::CheckBox) && widgets == 1 => {
                FieldValue::Button(None)
            }
            _ => field.switched_on(0),
        },
        FieldKind::Combo { is_editable, .. } => match (round, options) {
            (1, _) if *is_editable => FieldValue::text(words(form, id, round)),
            (_, 0) => choose(&[]),
            (0, _) => choose(&[options - 1]),
            _ => choose(&[0]),
        },
        FieldKind::List { is_multiple, .. } => match (round, options) {
            (_, 0) => choose(&[]),
            (0, 2..) if *is_multiple => choose(&[0, options - 1]),
            (0, _) => choose(&[options - 1]),
            _ => choose(&[0]),
        },
        _ => FieldValue::text(words(form, id, round)),
    }
}

/// Returns what a field has if nobody has filled it in.
fn empty(field: &Field) -> FieldValue {
    match field.kind {
        FieldKind::CheckBox => FieldValue::Button(None),
        // Some of them cannot be switched off again.
        FieldKind::Radio { .. } => FieldValue::Button(None),
        FieldKind::Combo { .. } | FieldKind::List { .. } => FieldValue::option(None),
        _ => FieldValue::text(""),
    }
}

fn go_through(
    test: &Test,
    original: &Original,
    is_broken: bool,
    row: &mut Row,
    keep: &mut impl FnMut(&'static str, &PdfFile) -> io::Result<()>,
) -> Checked<()> {
    let form = Arc::clone(original.form());
    let open = || {
        let fields = form.fields.iter().zip(0..);
        fields.filter(|(field, _)| field.is_open() && !field.widgets.is_empty())
    };
    row.filled = open().count();
    let round = |nth: usize| -> Values {
        open()
            .map(|(field, id)| (id, value(&form, id, field, nth)))
            .collect()
    };
    let (first, second) = (round(0), round(1));
    let emptied: Values = open().map(|(field, id)| (id, empty(field))).collect();

    let mut saved = None;
    for (step, values) in [("new", &first), ("changed", &second), ("emptied", &emptied)] {
        let from = saved.as_ref().unwrap_or(original);
        let mut written = values.clone();
        if is_broken && let Some(id) = values.keys().next() {
            // Something else in one of them.
            let other = match step {
                "emptied" => &first,
                _ => &emptied,
            };
            written.insert(*id, other[id].clone());
        }
        let changes = Changes {
            fields: written,
            draws_fields: true,
            ..Changes::none(original.page_count())
        };
        if step != "new" && !from.needs_rewrite(&changes) {
            return wrong(format!("{step}: old values stay in the file"));
        }
        let file = write(from, &changes)?;
        let new = reopen(original, file)?;
        keep(step, new.file())?;
        let said = check_values(step, &form, new.form(), values);
        let shown = test.compare(step, &new, values);
        if let (true, Err(Failure::Wrong(said)), Err(Failure::Wrong(shown))) =
            (is_broken, &said, &shown)
        {
            // Each of the two comparisons has to find it alone.
            return wrong(format!("{said}, and {shown}"));
        }
        said?;
        row.rounded_by = row.rounded_by.max(shown?);
        if new.form().has_xfa || has_seal(&new) {
            return wrong(format!("{step}: something for programs of Adobe is left"));
        }
        // What has been in the fields before, as far as it can be told from anything else.
        let before = match step {
            "new" => open()
                .map(|(field, id)| (id, field.value.clone()))
                .collect(),
            "changed" => first.clone(),
            _ => second.clone(),
        };
        for (id, old) in before {
            let FieldValue::Text(old) = old else { continue };
            let is_told = old.chars().count() >= 4 && values[&id] != FieldValue::Text(old.clone());
            let others = values.values().any(|value| match value {
                FieldValue::Text(text) => text.contains(&*old),
                _ => false,
            });
            let line = old.lines().next().unwrap_or_default();
            if is_told && !others && (says(new.file(), line.as_bytes()) || says_wide(&new, line)) {
                // Some texts of a form repeat what it proposes, such as the names of months.
                let is_ours = step != "new";
                let was_there = says(original.file(), line.as_bytes());
                if is_ours || was_there && !is_in_page(original, line) {
                    return wrong(format!("{step}: an old value is left in field {id}"));
                }
            }
        }
        saved = Some(new);
    }
    Ok(())
}

fn says_wide(file: &Original, text: &str) -> bool {
    let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    says(file.file(), &units)
}

/// Returns whether the pages show a text without the fields.
fn is_in_page(original: &Original, text: &str) -> bool {
    let doc = blatt_text::TextDocument::open(original.file());
    let doc = match doc {
        Ok(doc) => doc,
        Err(_) => return false,
    };
    (0..doc.page_count()).any(|page| {
        let all = doc.page_text(page).map(|page| page.text());
        all.is_ok_and(|all| all.contains(text))
    })
}

/// Checks what the file says about its fields.
fn check_values(step: &str, form: &Form, new: &Form, values: &Values) -> Checked<()> {
    if new.fields.len() != form.fields.len() {
        return wrong(format!("{step}: another number of fields"));
    }
    for (id, (old, new)) in (0..).zip(form.fields.iter().zip(&new.fields)) {
        let is_password = matches!(
            new.kind,
            FieldKind::Text {
                is_password: true,
                ..
            }
        );
        let expected = match values.get(&id) {
            Some(_) if is_password => &FieldValue::text(""),
            Some(value) => value,
            None => &old.value,
        };
        if !new.value.is_same(expected) {
            return wrong(format!("{step}: field {id} has another value"));
        }
        if (&old.name, &old.label, &old.kind) != (&new.name, &new.label, &new.kind) {
            return wrong(format!("{step}: field {id} is another one"));
        }
    }
    Ok(())
}

/// A page with fields.
struct Page {
    index: usize,
    size: Size,
    scale: f32,
    /// How the opened file looks, and how it looks without any fields.
    before: Option<Tile>,
    bare: Option<Tile>,
}

struct Test {
    renderer: HayroRenderer,
    form: Arc<Form>,
    pages: Vec<Page>,
}

impl Test {
    fn new(original: &Original) -> Self {
        let renderer = HayroRenderer::new();
        let form = Arc::clone(original.form());
        let pages: BTreeSet<u32> = (0..form.fields.len() as u32)
            .flat_map(|id| form.pages_of(id))
            .collect();
        let doc = renderer.open(original.file()).ok();
        let without = Changes {
            hidden_fields: (0..form.fields.len() as u32).collect(),
            ..Changes::none(original.page_count())
        };
        let bare = original
            .append(&without)
            .or_else(|_| original.rewrite(&without));
        let bare = bare.ok().map(|data| original.file().with_data(data));
        let bare = bare.and_then(|file| renderer.open(&file).ok());
        let pages = pages.into_iter().filter_map(|index| {
            let doc = doc.as_ref()?;
            let size = renderer.page_size(doc, index).ok()?;
            let scale = scale(size).max(LEAST_SCALE);
            let draw = |doc: &HayroDoc| picture(&renderer, doc, index, scale);
            Some(Page {
                index: index as usize,
                size,
                scale,
                before: draw(doc),
                bare: bare.as_ref().and_then(draw),
            })
        });
        let pages = pages.collect();
        Self {
            renderer,
            form,
            pages,
        }
    }

    /// Compares the pages with how they looked before. Beside the fields nothing may be different,
    /// and in them has to be what the window shows while somebody writes. Returns by how much other
    /// pixels are rounded differently.
    fn compare(&self, step: &str, new: &Original, values: &Values) -> Checked<u8> {
        let doc = match self.renderer.open(new.file()) {
            Ok(doc) => doc,
            Err(e) => return wrong(e.to_string()),
        };
        let mut rounded_by = 0;
        for page in &self.pages {
            let after = picture(&self.renderer, &doc, page.index as u32, page.scale);
            let (Some(before), Some(after)) = (&page.before, &after) else {
                if page.before.is_some() {
                    return wrong(format!("{step}: no picture"));
                }
                continue;
            };
            if (before.width, before.height) != (after.width, after.height) {
                return wrong(format!("{step}: another size"));
            }
            let mut is_field = vec![false; (before.width * before.height) as usize];
            for (id, field) in (0..).zip(&self.form.fields) {
                for (nth, widget) in field.widgets.iter().enumerate() {
                    if widget.page as usize != page.index || !widget.is_shown {
                        continue;
                    }
                    let area = pixels(page, before, widget.area.bounds(), EDGE);
                    for (x, y) in points(area) {
                        is_field[(y * before.width + x) as usize] = true;
                    }
                    if let (Some(value), Some(bare)) = (values.get(&id), &page.bare) {
                        self.compare_field(step, new, page, (id, nth), value, [bare, after])?;
                    }
                }
            }
            let pairs = before.rgba.as_chunks::<4>().0.iter();
            let pairs = pairs.zip(after.rgba.as_chunks::<4>().0).zip(is_field);
            let mut outside = 0;
            for ((from, to), _) in pairs.filter(|(_, is_field)| !is_field) {
                let differences = from.iter().zip(to).map(|(a, b)| a.abs_diff(*b));
                match differences.max().unwrap_or(0) {
                    difference if difference > ROUNDING => outside += 1,
                    difference => rounded_by = rounded_by.max(difference),
                }
            }
            if outside > 0 {
                return wrong(format!("{step}: {outside} pixels beside the fields"));
            }
        }
        Ok(rounded_by)
    }

    /// Compares a field with what the window has shown.
    fn compare_field(
        &self,
        step: &str,
        new: &Original,
        page: &Page,
        (id, widget): (FieldId, usize),
        value: &FieldValue,
        [bare, after]: [&Tile; 2],
    ) -> Checked<()> {
        let Some(field) = new.form().field(id) else {
            return wrong(format!("{step}: no field {id}"));
        };
        // That of a button is mostly a picture that the file has had before.
        if matches!(field.kind, FieldKind::CheckBox | FieldKind::Radio { .. }) {
            return Ok(());
        }
        let area = field.widgets[widget].area.bounds();
        let is_alone = !new
            .form()
            .fields
            .iter()
            .flat_map(|f| &f.widgets)
            .any(|other| {
                let [left, top, right, bottom] = other.area.bounds();
                let is_it = other.index == field.widgets[widget].index;
                let is_near =
                    left < area[2] && right > area[0] && top < area[3] && bottom > area[1];
                other.page as usize == page.index && !is_it && is_near
            });
        let sheet = new.sheet(id, widget, 0)?;
        let shown = sheet.file(value, [0.0; 2]).map(PdfFile::new);
        let shown = shown.and_then(|file| self.renderer.open(&file).ok());
        let shown = shown.and_then(|doc| picture(&self.renderer, &doc, 0, page.scale));
        let Some(shown) = shown.filter(|_| is_alone) else {
            return Ok(());
        };
        let at = |tile: &Tile, (x, y): (u32, u32)| -> [u8; 4] {
            tile.rgba.as_chunks::<4>().0[(y * tile.width + x) as usize]
        };
        let (mut different, mut dark) = (0, 0);
        for point in points(pixels(page, bare, area, 0.0)) {
            let want = at(&shown, point);
            dark += usize::from(want != WHITE);
            // Only on white paper, it is clear what it has to look like.
            if at(bare, point) == WHITE {
                let found = at(after, point);
                let differences = want.iter().zip(found).map(|(a, b)| a.abs_diff(b));
                different += usize::from(differences.max().unwrap_or(0) > ROUNDING);
            }
        }
        if different > 0 {
            return wrong(format!("{step}: {different} pixels differ in field {id}"));
        }
        if dark == 0 && !value.is_empty() {
            return wrong(format!("{step}: nothing to see in field {id}"));
        }
        Ok(())
    }

    /// Returns the list for the other program: in which files what can be seen in the fields, compared
    /// with the last one, in which they are empty.
    fn describe(&self, files: &[(&str, PdfFile)]) -> String {
        let mut list = String::new();
        let draw = |file: &PdfFile, page: &Page| {
            let doc = self.renderer.open(file).ok()?;
            picture(&self.renderer, &doc, page.index as u32, page.scale)
        };
        for page in &self.pages {
            let Some(empty) = files.last().and_then(|(_, file)| draw(file, page)) else {
                continue;
            };
            for (step, file) in files {
                let Some(shown) = draw(file, page) else {
                    continue;
                };
                let widgets = self.form.fields.iter().flat_map(|field| &field.widgets);
                let here = widgets.filter(|w| w.page as usize == page.index && w.is_shown);
                for widget in here {
                    let area = widget.area.bounds();
                    let Size { width, height } = page.size;
                    let sides = [
                        area[0] / width,
                        area[1] / height,
                        area[2] / width,
                        area[3] / height,
                    ];
                    let inside = pixels(page, &empty, area, 0.0);
                    let ink = difference(&empty, &shown, inside).unwrap_or([0.0; 4]);
                    let numbers: Vec<String> =
                        sides.iter().chain(&ink).map(f32::to_string).collect();
                    list += &format!("{step} {} {}\n", page.index, numbers.join(" "));
                }
            }
        }
        list
    }
}

/// Returns the sides of what is different in an area of two pictures, in shares of their size.
fn difference(a: &Tile, b: &Tile, area: [u32; 4]) -> Option<[f32; 4]> {
    /// What can be seen without looking twice. Other programs draw fine lines in other ways.
    const VISIBLE: u8 = 60;
    let at = |tile: &Tile, (x, y): (u32, u32)| -> [u8; 4] {
        tile.rgba.as_chunks::<4>().0[(y * tile.width + x) as usize]
    };
    let differs = |point: &(u32, u32)| {
        let pairs = at(a, *point).into_iter().zip(at(b, *point));
        pairs.map(|(a, b)| a.abs_diff(b)).max() > Some(VISIBLE)
    };
    let sides = points(area)
        .filter(differs)
        .map(|(x, y)| [x, y, x + 1, y + 1]);
    let sides = sides.reduce(|a, b| {
        let [left, top] = [0, 1].map(|i| a[i].min(b[i]));
        let [right, bottom] = [2, 3].map(|i| a[i].max(b[i]));
        [left, top, right, bottom]
    })?;
    let size = [a.width as f32, a.height as f32];
    Some([0, 1, 2, 3].map(|i| sides[i] as f32 / size[i % 2]))
}

/// Returns the pixels that an area of a page covers, with so many more around it.
fn pixels(page: &Page, tile: &Tile, area: [f32; 4], more: f32) -> [u32; 4] {
    let [left, top, right, bottom] = area;
    let across = tile.width as f32 / page.size.width;
    let down = tile.height as f32 / page.size.height;
    let within = |at: f32, most: u32| at.clamp(0.0, most as f32) as u32;
    [
        within((left * across).floor() - more, tile.width),
        within((top * down).floor() - more, tile.height),
        within((right * across).ceil() + more, tile.width),
        within((bottom * down).ceil() + more, tile.height),
    ]
}

fn points([left, top, right, bottom]: [u32; 4]) -> impl Iterator<Item = (u32, u32)> {
    (top..bottom).flat_map(move |y| (left..right).map(move |x| (x, y)))
}
