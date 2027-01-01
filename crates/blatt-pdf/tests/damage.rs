//! Writes files that are damaged at random. Whatever comes in, nothing may crash or hang.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use blatt_pdf::{
    Annotation, Changes, Edit, EditError, FieldKind, FieldValue, Markup, MarkupKind, Note,
    Original, PdfFile, Quad, Revised, undrawn,
};
use blatt_testkit::damage::Damage;
use blatt_testkit::{discussion, form, locked, pdf};
use hayro_syntax::Pdf;

/// Damaged versions of each file. The corpus tool tries many more, on real files.
const ROUNDS: u64 = 4000;
/// More than any of these small files can take, even on a slow computer.
const LIMIT: Duration = Duration::from_secs(60);

fn open(file: impl Into<Arc<[u8]>>) -> Result<Original, EditError> {
    Original::open(&PdfFile::new(file))
}

/// Files of each form: with a table, with packed objects, with both ways of appending, and encrypted.
fn files() -> Vec<Arc<[u8]>> {
    let pages = |count: usize| {
        let page = |i| {
            format!(
                "/MediaBox [0 0 100 {}] /Annots [<< /Contents (x) >>]",
                100 + i
            )
        };
        pdf::document((0..count).map(|i| (page(i), "BT /F 12 Tf (Text) Tj ET")))
    };
    let table = pages(4);
    let original = open(Arc::clone(&table)).unwrap();
    let packed = original.rewrite(&Changes::none(4)).unwrap();
    let on_table = original.append(&changes(4)).unwrap();
    let original = open(Arc::clone(&packed)).unwrap();
    let on_packed = original.append(&changes(4)).unwrap();
    let image = pdf::a4_with_image("", pdf::FULL_PAGE, (8, 8), "/I Do");
    // Rewritten, all of it would be in a single stream, of which any damage leaves nothing.
    let locked = locked::OPEN[0].1.into();
    vec![
        table,
        packed,
        on_table,
        on_packed,
        image,
        full(),
        marked(),
        discussion::file("/Rotate 90"),
        locked,
    ]
}

/// A file with markings, whose comments and answers hang together in every way.
fn marked() -> Arc<[u8]> {
    let mut b = pdf::PdfBuilder::default();
    let tree = b.reserve();
    let [page, root, element] = [(); 3].map(|()| b.reserve());
    let [first, second, window, answer] = [(); 4].map(|()| b.reserve());
    let area = "/Rect [9 9 50 20] /QuadPoints [9 20 50 20 9 9 50 9]";
    let form = b.add_stream_with("/Subtype /Form /BBox [9 9 50 20]", "9 9 41 11 re f");
    let look = format!("/AP << /N {form} 0 R >> /C [1 1 0]");
    b.set(
        first,
        format!(
            "<< /Subtype /Highlight {area} {look} /Contents (c) /Popup {window} 0 R /CA 0.5 \
             /StructParent 0 >>"
        ),
    );
    b.set(
        second,
        format!("<< /Subtype /Squiggly {area} {look} /IRT {first} 0 R /RT /Group >>"),
    );
    b.set(
        window,
        format!("<< /Subtype /Popup /Rect [0 0 9 9] /Parent {first} 0 R >>"),
    );
    b.set(
        answer,
        format!("<< /Subtype /Text /Rect [0 0 9 9] /IRT {second} 0 R /RC (<p>a</p>) >>"),
    );
    let inline = format!("<< /Subtype /StrikeOut {area} {look} >>");
    b.set(
        page,
        format!(
            "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 99 99] /Rotate 90 \
             /Annots [{first} 0 R {second} 0 R {window} 0 R {answer} 0 R {inline}] >>"
        ),
    );
    b.set(
        root,
        format!("<< /K {element} 0 R /ParentTree << /Nums [0 {element} 0 R] >> >>"),
    );
    b.set(
        element,
        format!("<< /S /Annot /P {root} 0 R /K << /Type /OBJR /Obj {first} 0 R >> >>"),
    );
    b.finish(tree, &[page], &format!("/StructTreeRoot {root} 0 R"))
}

/// A small file that tells about its pages in all the places where that is possible.
fn full() -> Arc<[u8]> {
    let mut b = pdf::PdfBuilder::default();
    let tree = b.reserve();
    let [first, second] = [(); 2].map(|()| b.reserve());
    let form = b.add_stream_with("/Subtype /Form /BBox [0 0 9 9]", "/P /W BDC EMC");
    let resources = b.add(format!(
        "<< /XObject << /X {form} 0 R /Y {form} 0 R >> /Properties << /W << /ActualText (w) >> >> >>"
    ));
    let content = b.add_stream("/X Do");
    let [root, element] = [(); 2].map(|()| b.reserve());
    let [outline, one, two] = [(); 3].map(|()| b.reserve());
    let field = b.reserve();
    for (page, other) in [(first, second), (second, first)] {
        let link = format!("<< /Subtype /Link /Rect [0 0 9 9] /Dest [{other} 0 R /Fit] >>");
        let widget = b.add(format!(
            "<< /Subtype /Widget /Rect [0 0 9 9] /P {page} 0 R /Parent {field} 0 R >>"
        ));
        b.set(
            page,
            format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 99 99] /StructParents 0 \
                 /Contents {content} 0 R /Resources {resources} 0 R /Annots [{link} {widget} 0 R] >>"
            ),
        );
    }
    let widgets = format!("{} 0 R {} 0 R", field + 1, field + 2);
    b.set(
        field,
        format!("<< /T (f) /FT /Tx /V (v) /Kids [{widgets}] >>"),
    );
    b.set(
        outline,
        format!("<< /First {one} 0 R /Last {one} 0 R /Count 2 >>"),
    );
    b.set(one, format!(
        "<< /Title (1) /Parent {outline} 0 R /Dest [{first} 0 R /Fit] /First {two} 0 R /Last {two} 0 R /Count 1 >>"
    ));
    b.set(two, format!("<< /Title (2) /Parent {one} 0 R /Dest (n) >>"));
    b.set(root, format!(
        "<< /K {element} 0 R /ParentTree << /Nums [0 [{element} 0 R]] >> /IDTree << /Names [(i) {element} 0 R] >> >>"
    ));
    b.set(element, format!(
        "<< /S /P /Alt (a) /P {root} 0 R /Pg {first} 0 R /K [0 << /MCID 1 /Pg {second} 0 R >>] >>"
    ));
    let extra = format!(
        "/Outlines {outline} 0 R /StructTreeRoot {root} 0 R /AcroForm << /Fields [{field} 0 R] >> \
         /Names << /Dests << /Names [(n) [{second} 0 R /Fit]] >> >> \
         /PageLabels << /Nums [0 << /S /r >>] >>"
    );
    b.finish(tree, &[first, second], &extra)
}

/// Changes that need everything there is: a new tree, a turn and new objects.
fn changes(page_count: usize) -> Changes {
    let mut changes = Changes::none(page_count);
    changes.pages.reverse();
    changes.pages[0].quarter_turns = 1;
    let areas = [Quad::upright(10.0, 10.0, 50.0, 20.0)];
    let highlight = Markup::new(MarkupKind::Highlight, areas, [255, 230, 51]);
    changes.pages[0].annotations = vec![
        Annotation::Markup(highlight),
        Annotation::Note(Note::new([60.0, 60.0], [255, 230, 51], "Notiz ß")),
    ];
    changes
}

/// Writes a file in both ways and returns how many of them have worked.
fn write(data: Vec<u8>) -> usize {
    let Ok(original) = open(data) else {
        return 0;
    };
    let pdf = Pdf::new_with_password(Arc::new(Arc::clone(original.file().data())), "");
    for page in pdf.iter().flat_map(|pdf| pdf.pages().iter()) {
        undrawn(page);
    }
    // hayro opens some files in which it finds no pages.
    if original.page_count() == 0 {
        let nothing = original.rewrite(&Changes::none(0));
        assert!(matches!(nothing, Err(EditError::InvalidChanges(_))));
        return 0;
    }
    let changes = changes(original.page_count());
    let appended = original.append(&changes);
    let is_good = appended.is_ok_and(|file| original.check(&changes, &file).is_ok());
    let rewritten = original.rewrite(&changes);
    if let Ok(file) = &rewritten {
        let again = open(Arc::clone(file)).expect("it is whole again");
        assert_eq!(again.page_count(), changes.pages.len());
        again
            .append(&changes)
            .expect("its cross-references are, too");
    }
    let mut fewer = changes;
    fewer.pages.pop();
    if !fewer.pages.is_empty()
        && let Ok(file) = original.rewrite(&fewer)
    {
        let again = open(file).expect("it is whole again");
        assert_eq!(again.page_count(), fewer.pages.len());
    }
    change_annotations(&original);
    usize::from(is_good) + usize::from(rewritten.is_ok())
}

/// Edits and deletes the annotations that are still there, each in another way by turns.
fn change_annotations(original: &Original) {
    for nth in 0..4 {
        let mut changes = Changes::none(original.page_count());
        let mut has_any = false;
        for (page, change) in changes.pages.iter_mut().enumerate() {
            for (i, existing) in original.annotations(page).iter().enumerate() {
                let is_note = matches!(existing.annotation, Annotation::Note(_));
                let revised = match (i + nth) % 4 {
                    0 => Revised::Deleted,
                    1 => Revised::Edited(Edit::recolored([1, 2, 3])),
                    2 if is_note => Revised::Edited(Edit::moved([30.0, 40.0])),
                    _ => Revised::Edited(Edit::rewritten("new\nß")),
                };
                change.revised.insert(existing.index, revised);
                has_any = true;
            }
        }
        if !has_any {
            return;
        }
        if let Ok(file) = original.append(&changes) {
            let _ = original.check(&changes, &file);
        }
        if let Ok(file) = original.rewrite(&changes) {
            let again = open(file).expect("it is whole again");
            assert_eq!(again.page_count(), original.page_count());
        }
    }
}

/// Files with forms: one with a field of each kind, one where everything hangs together in the wrong
/// way, one without pictures, one with a font that only a picture has, and an encrypted one.
fn forms() -> Vec<Arc<[u8]>> {
    let widget = "/Type /Annot /Subtype /Widget /F 4 /MK << /BC [0 0 0] /BG [1] /R 90 >>";
    let objects = [
        "<< /T (a) /FT /Tx /DA (/Helv 0 Tf 0 g) /V (inherited) /Kids [@1 @2 @0] >>".to_owned(),
        format!("<< {widget} /Parent @0 /T (b) /Rect [9 9 90 30] /Ff 4096 /Parent @2 >>"),
        format!(
            "<< {widget} /Parent @1 /Rect [9 40 90 60] /AP << /N @3 >> /Ff 16777216 /MaxLen 3 >>"
        ),
        form::picture(80, 20, "BT /Helv 9 Tf (old) Tj ET"),
        format!(
            "<< {widget} /FT /Ch /T (c) /Rect [9 70 90 95] /Opt [(1) [(2) (x)] @3] /V [(1) (2)] >>"
        ),
        format!(
            "<< {widget} /FT /Btn /T (d) /Rect [95 9 99 30] /AP << /N << /On @3 >> >> /Ff 32768 >>"
        ),
    ];
    let page = ("/MediaBox [0 0 99 99] /Rotate 90", &[1, 2, 4, 5][..]);
    let entries = format!(
        "{} /Fields [@0 @4 @5 @4] /NeedAppearances true",
        form::FONTS
    );
    // Nobody needs the font of the picture but this text.
    let own = [
        format!(
            "<< {widget} /FT /Tx /T (a) /Rect [9 9 90 30] /V <FEFF0141> /DV (z9) /MaxLen 1 \
             /Copy [(z9) << /Of /z9 >>] /AP << /N @1 >> >>"
        ),
        form::stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 81 21] /Resources << /Font << /Own << \
             /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Differences \
             [1 /Lslash] >> >> >> >>",
            "BT /Own 9 Tf <01> Tj ET",
        ),
        format!(
            "<< {widget} /FT /Ch /Ff 131072 /T (b) /Rect [9 40 90 60] /Copy (Zebra) /DV (z9) \
             /Opt [[(z9) (Zebra)] [(l9) <FEFF0416>]] /V (z9) >>"
        ),
    ];
    let page_of_own = ("/MediaBox [0 0 99 99]", &[0, 2][..]);
    let entries_of_own = format!("{} /Fields [@0 @2]", form::FONTS);
    vec![
        form::sample(),
        form::file(&entries, &[page, page], &objects),
        form::file(&entries_of_own, &[page_of_own], &own),
        locked::FORMS[0].2.into(),
    ]
}

/// Reads the form of a file, fills in everything that is there, and writes it in both ways. Returns how
/// many of them have worked.
fn fill(data: Vec<u8>) -> usize {
    let Ok(original) = open(data) else {
        return 0;
    };
    let form = original.form();
    if original.page_count() == 0 {
        return 0;
    }
    let mut changes = Changes::none(original.page_count());
    changes.draws_fields = true;
    for (field, id) in form
        .fields
        .iter()
        .zip(0..)
        .filter(|(field, _)| field.is_open())
    {
        let chosen = |count: usize| FieldValue::option((count as u32).checked_sub(1));
        let value = match &field.kind {
            FieldKind::CheckBox | FieldKind::Radio { .. } => {
                field.clicked(field.widgets.len().saturating_sub(1), &field.value)
            }
            FieldKind::Combo { options, .. } | FieldKind::List { options, .. } => {
                chosen(options.len())
            }
            FieldKind::Text { max_len, .. } => {
                let most = max_len.map_or(usize::MAX, |most| most as usize);
                let text: String = "ŁжGröße 1\nx".chars().take(most).collect();
                form.unwritable(id, &text);
                FieldValue::text(text)
            }
            _ => continue,
        };
        for (nth, widget) in field.widgets.iter().enumerate() {
            if let Some(layout) = form.layout(id, nth, "some words\n") {
                layout.scrolled(3, [0.0; 2]);
                layout.areas(0, 5);
            }
            if let Ok(sheet) = original.sheet(id, nth, 1) {
                let _ = sheet.file(&value, [1.0, 2.0]);
            }
            widget.style.in_box([1.0, 1.0]);
        }
        changes.fields.insert(id, value);
    }
    original.needs_rewrite(&changes);
    let appended = original.append(&changes);
    let is_good = appended.is_ok_and(|file| original.check(&changes, &file).is_ok());
    let rewritten = original.rewrite(&changes);
    if let Ok(file) = &rewritten {
        let again = open(Arc::clone(file)).expect("it is whole again");
        assert_eq!(again.page_count(), original.page_count());
        again.form();
    }
    changes.pages.pop();
    if !changes.pages.is_empty() {
        let _ = original.rewrite(&changes);
    }
    usize::from(is_good) + usize::from(rewritten.is_ok())
}

#[test]
fn damaged_forms_neither_crash_nor_hang() {
    try_all(forms(), fill);
}

#[test]
fn damaged_files_neither_crash_nor_hang() {
    try_all(files(), write);
}

/// Damages each of the files again and again. `write` returns what has worked with one of them.
fn try_all(files: Vec<Arc<[u8]>>, write: fn(Vec<u8>) -> usize) {
    let tests: Vec<_> = files
        .into_iter()
        .enumerate()
        .map(|(i, file)| {
            thread::spawn(move || {
                let (next, seeds) = mpsc::channel();
                let (done, results) = mpsc::channel();
                let writer = thread::spawn(move || {
                    for seed in seeds {
                        done.send(write(Damage::new(seed).apply(&file))).unwrap();
                    }
                });
                let mut written = 0;
                for seed in 0..ROUNDS {
                    next.send(seed).unwrap();
                    match results.recv_timeout(LIMIT) {
                        Ok(count) => written += count,
                        Err(e) => panic!("file {i} with seed {seed}: {e}"),
                    }
                }
                drop(next);
                writer.join().unwrap();
                written
            })
        })
        .collect();
    for test in tests {
        let written = test.join().unwrap();
        // Otherwise the damage is so bad that this tests nothing.
        assert!(written > ROUNDS as usize / 4, "only {written} were written");
    }
}
