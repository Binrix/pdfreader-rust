//! Writes files that are damaged at random. Whatever comes in, nothing may crash or hang.

use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use blatt_pdf::{
    Annotation, Changes, Edit, EditError, Markup, MarkupKind, Note, Original, PdfFile, Quad,
    Revised, undrawn,
};
use blatt_testkit::damage::Damage;
use blatt_testkit::{discussion, locked, pdf};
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

#[test]
fn damaged_files_neither_crash_nor_hang() {
    let tests: Vec<_> = files()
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
