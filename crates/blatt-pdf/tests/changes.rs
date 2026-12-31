//! Changes small files in both ways and looks at the pages with hayro.

use std::sync::Arc;

use blatt_pdf::{Annotation, Changes, EditError, Highlight, Original, Page, Rect};
use blatt_render::{PdfFile, Renderer, Tile, TileRequest};
use blatt_render_hayro::HayroRenderer;
use blatt_testkit::backend::{BLACK_CORNER, a4_with_black_corner, pixel, render, whole_page};
use blatt_testkit::{locked, pdf};
use hayro_syntax::Pdf;
use hayro_syntax::object::{Array, Dict, Object, ObjectIdentifier};

const WHITE: [u8; 4] = [255; 4];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const YELLOW: [u8; 3] = [255, 230, 51];

fn open(file: impl Into<Arc<[u8]>>) -> Result<Original, EditError> {
    Original::open(&PdfFile::new(file))
}

/// Writes a file of objects with these numbers and generations and a table that lists them.
fn file(objects: &[(u32, u16, &str)], trailer: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut table = String::from("xref\n0 1\n0000000000 65535 f \n");
    for (number, generation, body) in objects {
        let position = out.len();
        table += &format!("{number} 1\n{position:010} {generation:05} n \n");
        out.extend(format!("{number} {generation} obj\n{body}\nendobj\n").bytes());
    }
    let position = out.len();
    let end = format!("trailer\n<< {trailer} >>\nstartxref\n{position}\n%%EOF\n");
    [out, table.into_bytes(), end.into_bytes()].concat()
}

/// Writes a file of objects that are numbered from 1 on, and a stream that lists them.
fn file_with_stream(objects: &[String], trailer: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.5\n".to_vec();
    let mut entries = vec![0; 3];
    let entry = |position: usize| [1, (position >> 8) as u8, position as u8];
    for (i, body) in objects.iter().enumerate() {
        entries.extend(entry(out.len()));
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
    }
    let position = out.len();
    entries.extend(entry(position));
    let number = objects.len() + 1;
    let (size, len) = (number + 1, entries.len());
    let dict = format!("<< /Type /XRef /W [1 2 0] /Size {size} /Length {len} {trailer} >>");
    out.extend(format!("{number} 0 obj\n{dict}\nstream\n").bytes());
    out.extend(entries);
    out.extend(format!("\nendstream\nendobj\nstartxref\n{position}\n%%EOF\n").bytes());
    out
}

fn stream(content: &str) -> String {
    format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    )
}

/// Writes pages that are 100 points wide and higher by 10 points each, starting with 100.
fn pages(count: usize) -> Arc<[u8]> {
    let page = |i| format!("/MediaBox [0 0 100 {}]", 100 + 10 * i);
    pdf::document((0..count).map(|i| (page(i), "0 0 50 50 re f")))
}

fn order(sources: &[usize]) -> Changes {
    Changes {
        pages: sources.iter().copied().map(Page::new).collect(),
    }
}

fn turned(quarter_turns: u8) -> Changes {
    let mut changes = Changes::none(1);
    changes.pages[0].quarter_turns = quarter_turns;
    changes
}

fn highlighted(areas: &[[f32; 4]]) -> Changes {
    let area = |[x0, y0, x1, y1]: &[f32; 4]| Rect {
        x0: *x0,
        y0: *y0,
        x1: *x1,
        y1: *y1,
    };
    let mut changes = Changes::none(1);
    changes.pages[0].annotations = vec![Annotation::Highlight(Highlight {
        areas: areas.iter().map(area).collect(),
        color: YELLOW,
    })];
    changes
}

/// Changes a file in both ways, and checks the results.
fn both(file: impl Into<Arc<[u8]>>, changes: &Changes) -> [Arc<[u8]>; 2] {
    let original = open(file).unwrap();
    let appended = original.append(changes).unwrap();
    original.check(changes, &appended).unwrap();
    [appended, original.rewrite(changes).unwrap()]
}

fn draw(file: &Arc<[u8]>, page: u32) -> Tile {
    let renderer = HayroRenderer::new();
    let doc = renderer.open(&PdfFile::new(Arc::clone(file))).unwrap();
    let request = TileRequest {
        page,
        ..whole_page(1.0)
    };
    render(&renderer, &doc, &request)
}

/// Returns width and height of all pages.
fn sizes(file: &Arc<[u8]>) -> Vec<(u32, u32)> {
    let renderer = HayroRenderer::new();
    let doc = renderer.open(&PdfFile::new(Arc::clone(file))).unwrap();
    let pages = 0..renderer.page_count(&doc);
    let size = pages.map(|page| renderer.page_size(&doc, page).unwrap());
    size.map(|size| (size.width as u32, size.height as u32))
        .collect()
}

fn parse(file: &Arc<[u8]>) -> Pdf {
    Pdf::new(Arc::new(Arc::clone(file))).unwrap()
}

/// Returns everything that is in a file, with streams unpacked.
fn everything(file: &Arc<[u8]>) -> String {
    let pdf = parse(file);
    let text = |object: Object<'_>| match object {
        Object::Stream(stream) => {
            let data = stream.decoded().unwrap_or_default();
            format!("{:?}{}", stream.dict(), String::from_utf8_lossy(&data))
        }
        other => format!("{other:?}"),
    };
    let objects: Vec<_> = pdf.objects().into_iter().map(text).collect();
    format!("{}{}", String::from_utf8_lossy(file), objects.join("\n"))
}

#[test]
fn the_original_stays_byte_for_byte() {
    let file = a4_with_black_corner();
    let original = open(Arc::clone(&file)).unwrap();
    let unchanged = original.append(&Changes::none(1)).unwrap();
    assert!(Arc::ptr_eq(&unchanged, &file));

    let first = original.append(&turned(2)).unwrap();
    assert!(first.starts_with(&file));
    // Nothing piles up: every version starts from the original.
    let again = original.append(&turned(2)).unwrap();
    assert_eq!(first, again);
    let other = original.append(&turned(3)).unwrap();
    assert_eq!(first.len(), other.len());
    assert_ne!(first, other);
    assert_eq!(
        original.append(&turned(4)).unwrap(),
        file,
        "all the way round"
    );
}

#[test]
fn rewriting_always_gives_the_same_bytes() {
    let original = open(pages(3)).unwrap();
    let changes = order(&[2, 0]);
    let written = original.rewrite(&changes).unwrap();
    assert_eq!(written, original.rewrite(&changes).unwrap());
    let again = open(pages(3)).unwrap();
    assert_eq!(written, again.rewrite(&changes).unwrap());
}

#[test]
fn pages_turn_clockwise() {
    // A black corner at the top left, as seen before the turn.
    for (turns, size, corner) in [
        (1, (842, 595), (841, 0)),
        (2, (595, 842), (594, 841)),
        (3, (842, 595), (0, 594)),
        (5, (842, 595), (841, 0)),
    ] {
        for file in both(a4_with_black_corner(), &turned(turns)) {
            let tile = draw(&file, 0);
            assert_eq!((tile.width, tile.height), size, "{turns}");
            assert_eq!(pixel(&tile, corner.0, corner.1), BLACK, "{turns}");
            let opposite = (size.0 - 1 - corner.0, size.1 - 1 - corner.1);
            assert_eq!(pixel(&tile, opposite.0, opposite.1), WHITE, "{turns}");
        }
    }
    // On top of a rotation that is already there.
    for file in both(pdf::a4("/Rotate 270", BLACK_CORNER), &turned(1)) {
        assert_eq!(sizes(&file), [(595, 842)]);
        assert_eq!(pixel(&draw(&file, 0), 0, 0), BLACK);
    }
}

#[test]
fn pages_can_move_and_go() {
    for (sources, heights) in [
        (&[2, 0, 1][..], &[120, 100, 110][..]),
        (&[2, 1], &[120, 110]),
        (&[1], &[110]),
    ] {
        for file in both(pages(3), &order(sources)) {
            let sizes = sizes(&file);
            assert!(sizes.iter().map(|size| &size.1).eq(heights), "{sizes:?}");
        }
    }
}

/// A tree with pages on two levels. They inherit what they need: the first two get the
/// size and the rotation from the inner node, the last one all it has from the root.
fn nested() -> Vec<u8> {
    let page = "<< /Type /Page /Parent 3 0 R /Contents 9 0 R >>";
    file(
        &[
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                0,
                "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 3 /MediaBox [0 0 300 100] \
                 /Resources 10 0 R >>",
            ),
            (
                3,
                0,
                "<< /Type /Pages /Parent 2 0 R /Kids [4 0 R 5 0 R] /Count 2 \
                 /CropBox [0 0 200 100] /Rotate 90 >>",
            ),
            (4, 0, page),
            (5, 0, &page.replace("/Contents", "/Rotate 0 /Contents")),
            (6, 0, &page.replace("3 0 R", "2 0 R")),
            (9, 0, &stream("/X Do")),
            (10, 0, "<< /XObject << /X 11 0 R >> >>"),
            (
                11,
                0,
                "<< /Type /XObject /Subtype /Form /BBox [0 0 50 50] /Length 14 >>\nstream\n\
                 0 0 50 50 re f\nendstream",
            ),
        ],
        "/Size 12 /Root 1 0 R",
    )
}

#[test]
fn moved_pages_take_along_what_they_have_inherited() {
    let before: Arc<[u8]> = nested().into();
    assert_eq!(sizes(&before), [(100, 200), (200, 100), (300, 100)]);
    for file in both(nested(), &order(&[2, 1, 0])) {
        assert_eq!(sizes(&file), [(300, 100), (200, 100), (100, 200)]);
        for (page, source) in [(0, 2), (1, 1), (2, 0)] {
            assert_eq!(draw(&file, page).rgba, draw(&before, source).rgba);
        }
        // The form is black, so the resources have come along as well.
        assert_eq!(pixel(&draw(&file, 0), 10, 90), BLACK);
    }
}

#[test]
fn a_page_may_be_a_part_of_the_tree() {
    let page = "<< /Type /Page /MediaBox [0 0 100 100] /Contents 3 0 R >>";
    let tree = format!("<< /Type /Pages /Count 2 /Kids [{page} {page}] >>");
    let file = file(
        &[
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, 0, &tree.replacen("100 100", "100 150", 1)),
            (3, 0, &stream("0 0 50 50 re f")),
        ],
        "/Size 4 /Root 1 0 R",
    );
    let mut changes = Changes::none(2);
    changes.pages[1].quarter_turns = 1;
    for file in both(file.clone(), &changes) {
        assert_eq!(sizes(&file), [(100, 150), (100, 100)]);
        let turned = draw(&file, 1);
        assert_eq!(pixel(&turned, 10, 10), BLACK);
        assert_eq!(pixel(&turned, 90, 90), WHITE);
    }
    for file in both(file, &order(&[1, 0])) {
        assert_eq!(sizes(&file), [(100, 100), (100, 150)]);
    }
}

#[test]
fn text_shines_through_a_highlight() {
    // The left half of the page is black, so half of the marked area is.
    let file = pdf::a4("", "0 0 297 842 re f");
    for file in both(file, &highlighted(&[[200.0, 100.0, 400.0, 120.0]])) {
        let tile = draw(&file, 0);
        assert_eq!(pixel(&tile, 250, 110), BLACK);
        let [red, green, blue] = YELLOW;
        assert_eq!(pixel(&tile, 350, 110), [red, green, blue, 255]);
        assert_eq!(pixel(&tile, 350, 95), WHITE);
        assert_eq!(pixel(&tile, 350, 125), WHITE);
        assert_eq!(pixel(&tile, 405, 110), WHITE);
    }
}

#[test]
fn areas_are_where_the_page_shows_them() {
    let areas = [[10.0, 20.0, 60.0, 30.0], [10.0, 40.0, 30.0, 50.0]];
    let mut changes = highlighted(&areas);
    for rotation in [0, 90, 180, 270] {
        let page = format!("/MediaBox [0 0 300 300] /CropBox [50 20 250 170] /Rotate {rotation}");
        let file = pdf::one_page(&page, "");
        for file in both(Arc::clone(&file), &changes) {
            let tile = draw(&file, 0);
            for y in 0..tile.height {
                for x in 0..tile.width {
                    let is_in = |[x0, y0, x1, y1]: &[f32; 4]| {
                        (*x0..*x1).contains(&(x as f32)) && (*y0..*y1).contains(&(y as f32))
                    };
                    let is_marked = pixel(&tile, x, y) != WHITE;
                    assert_eq!(areas.iter().any(is_in), is_marked, "({x}, {y}) {rotation}");
                }
            }
        }
        // A turn takes the highlight along: the left end of a line is now at the top.
        changes.pages[0].quarter_turns = 1;
        for file in both(file, &changes) {
            let tile = draw(&file, 0);
            assert_ne!(pixel(&tile, tile.width - 25, 11), WHITE, "{rotation}");
            assert_eq!(pixel(&tile, tile.width - 25, 61), WHITE, "{rotation}");
        }
        changes.pages[0].quarter_turns = 0;
    }
}

#[test]
fn annotations_that_were_there_stay() {
    let objects = |annotations: &str| {
        file(
            &[
                (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
                (2, 0, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
                (
                    3,
                    0,
                    &format!("<< /Type /Page /Parent 2 0 R /Annots {annotations} >>"),
                ),
                (4, 0, "[5 0 R]"),
                (5, 0, "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] >>"),
            ],
            "/Size 6 /Root 1 0 R",
        )
    };
    for annotations in ["[5 0 R]", "4 0 R"] {
        for file in both(objects(annotations), &highlighted(&[[1.0, 1.0, 2.0, 2.0]])) {
            let pdf = parse(&file);
            let page = pdf.pages()[0].raw();
            let annotations = page.get::<Array<'_>>("Annots").unwrap();
            let kinds = annotations.iter::<Dict<'_>>().map(|annotation| {
                let kind = annotation.get::<hayro_syntax::object::Name<'_>>("Subtype");
                kind.unwrap().as_str().to_owned()
            });
            assert_eq!(kinds.collect::<Vec<_>>(), ["Link", "Highlight"]);
        }
    }
}

#[test]
fn a_removed_page_leaves_the_file_when_it_is_rewritten() {
    let mut b = pdf::PdfBuilder::default();
    let tree = b.reserve();
    let secret = b.add_stream("(secret) Tj");
    let page = "/Type /Page /MediaBox [0 0 100 100]";
    let first = b.add(format!("<< {page} /Parent {tree} 0 R >>"));
    let link = format!("<< /Subtype /Link /Rect [0 0 9 9] /Dest [{first} 0 R /Fit] >>");
    let removed = b.reserve();
    b.set(
        removed,
        format!("<< {page} /Parent {tree} 0 R /Contents {secret} 0 R /Annots [{link}] >>"),
    );
    let last = b.add(format!(
        "<< {page} /Parent {tree} 0 R /Annots [<< /Subtype /Link /Rect [0 0 9 9] \
         /Dest [{removed} 0 R /Fit] >>] >>"
    ));
    let extra = format!("/OpenAction [{removed} 0 R /Fit]");
    let file = b.finish(tree, &[first, removed, last], &extra);

    let original = open(file).unwrap();
    let changes = order(&[0, 2]);
    assert!(original.needs_rewrite(&changes));
    assert!(!original.needs_rewrite(&order(&[2, 1, 0])));
    assert!(everything(&original.append(&changes).unwrap()).contains("secret"));
    let written = original.rewrite(&changes).unwrap();
    assert!(!everything(&written).contains("secret"));

    // Whatever has led to the page is gone as well.
    let pdf = parse(&written);
    let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap();
    assert!(!catalog.contains_key("OpenAction"));
    let links = pdf.pages()[1].raw().get::<Array<'_>>("Annots").unwrap();
    assert_eq!(links.raw_iter().count(), 0);
}

#[test]
fn appending_keeps_the_form_of_the_cross_references() {
    let table = open(pages(2)).unwrap();
    // The newest cross-references are found with the last number of the file.
    let newest = |file: &[u8]| {
        let text = String::from_utf8_lossy(file).into_owned();
        let position = text.lines().rev().nth(1).unwrap().parse::<usize>().unwrap();
        file[position..].to_vec()
    };
    let appended = table.append(&order(&[1, 0])).unwrap();
    assert!(newest(&appended).starts_with(b"xref\n"));

    let packed = table.rewrite(&Changes::none(2)).unwrap();
    let packed = open(packed).unwrap();
    let appended = packed.append(&order(&[1, 0])).unwrap();
    let section = String::from_utf8_lossy(&newest(&appended)).into_owned();
    assert!(section.contains("/Type/XRef"), "{section}");
    assert_eq!(sizes(&appended), [(100, 110), (100, 100)]);

    // What was appended can be appended to.
    let twice = open(appended).unwrap().append(&order(&[1, 0])).unwrap();
    assert_eq!(sizes(&twice), [(100, 100), (100, 110)]);
}

#[test]
fn new_objects_never_take_the_number_of_old_ones() {
    // The file has an object 7, although it claims to end with 3.
    let source = file(
        &[
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                0,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>",
            ),
            (3, 0, "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>"),
            (7, 0, &stream("0 0 50 50 re f")),
        ],
        "/Size 4 /Root 1 0 R",
    );
    for file in both(source, &highlighted(&[[60.0, 10.0, 90.0, 20.0]])) {
        let tile = draw(&file, 0);
        assert_eq!(pixel(&tile, 10, 90), BLACK, "the content is still there");
        assert_ne!(pixel(&tile, 70, 15), WHITE, "and the highlight is as well");
    }
}

#[test]
fn new_objects_never_stand_in_for_missing_ones() {
    // A file may refer to objects that it does not have. They count as `null` and have to stay
    // missing. The next numbers would be 7 and 8.
    let missing = [7, 8, 10];
    let refers = "[7 0 R 8 0 R 10 0 R]";
    let nothing = String::new;
    for (page, content, trailer) in [
        (format!("/Annots {refers}"), nothing(), nothing()),
        (nothing(), format!("/A << /B {refers} >>"), nothing()),
        (nothing(), nothing(), format!("/A {refers}")),
    ] {
        let kid = "/Type /Page /Parent 2 0 R /MediaBox [0 0 100 100]";
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
            format!("<< {kid} /Contents 5 0 R >>"),
            format!("<< {kid} {page} >>"),
            format!("<< /Length 0 {content} >>\nstream\n\nendstream"),
        ];
        let trailer = format!("/Root 1 0 R {trailer}");
        // The stream is an object as well and becomes number 6.
        let with_stream = file_with_stream(&objects, &trailer);
        objects.push("null".into());
        let objects: Vec<_> = (1..).zip(&objects).map(|(i, o)| (i, 0, &o[..])).collect();
        let with_table = file(&objects, &format!("/Size 7 {trailer}"));

        for source in [with_table, with_stream] {
            let mut changes = Changes::none(2);
            changes.pages[0] = highlighted(&[[60.0, 10.0, 90.0, 20.0]]).pages.remove(0);
            let marked = both(source.clone(), &changes);
            for file in &marked {
                assert_ne!(pixel(&draw(file, 0), 70, 15), WHITE, "{page}{content}");
                assert_eq!(pixel(&draw(file, 1), 70, 15), WHITE, "{page}{content}");
            }
            // Adds nothing but cross-references, which are an object of their own in a stream.
            let mut changes = Changes::none(2);
            changes.pages[0].quarter_turns = 1;
            let [turned, _] = both(source, &changes);

            for file in [&marked[0], &turned] {
                let pdf = parse(file);
                for number in missing {
                    let id = ObjectIdentifier::new(number, 0);
                    let object = pdf.xref().get::<Object<'_>>(id);
                    assert!(object.is_none(), "{number} is {object:?}");
                }
            }
        }
    }
}

/// A page showing a black square, with an object 7 that only the older part of the file lists.
///
/// `end` writes the newer part, given the position of the older table and its own.
fn in_two_parts(end: impl Fn(usize, usize) -> String) -> Vec<u8> {
    let older = file(
        &[
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (
                2,
                0,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 100 100] >>",
            ),
            (3, 0, "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>"),
            (7, 0, &stream("0 0 50 50 re f")),
        ],
        "/Size 4 /Root 1 0 R",
    );
    let table = older.windows(4).position(|text| text == b"xref").unwrap();
    let position = older.len();
    let end = end(table, position);
    [older, end.into_bytes()].concat()
}

#[test]
fn all_parts_of_a_file_count() {
    let table = |rest: &str, position: usize| {
        let trailer = format!("trailer\n<< /Size 4 /Root 1 0 R {rest} >>");
        format!("xref\n0 0\n{trailer}\nstartxref\n{position}\n%%EOF\n")
    };
    let linked = in_two_parts(|older, this| table(&format!("/Prev {older}"), this));
    // Leads back to itself, as in a file of the corpus. Only a search finds the older objects.
    let circular = in_two_parts(|_, this| table(&format!("/Prev {this}"), this));
    // Has a table for old programs and a stream for new ones.
    let hybrid = in_two_parts(|older, this| {
        let entries = "/Type /XRef /W [1 1 1] /Index [9 1] /Size 10 /Root 1 0 R /Length 3";
        let packed = format!("9 0 obj\n<< {entries} >>\nstream\n\0\0\0\nendstream\nendobj\n");
        let rest = format!("/Prev {older} /XRefStm {this}");
        packed.clone() + &table(&rest, this + packed.len())
    });
    for (file, name) in [
        (linked, "linked"),
        (circular, "circular"),
        (hybrid, "hybrid"),
    ] {
        for file in both(file, &highlighted(&[[60.0, 10.0, 90.0, 20.0]])) {
            let tile = draw(&file, 0);
            assert_eq!(
                pixel(&tile, 10, 90),
                BLACK,
                "{name}: the content is still there"
            );
            assert_ne!(
                pixel(&tile, 70, 15),
                WHITE,
                "{name}: and the highlight is as well"
            );
        }
    }
    let nowhere = in_two_parts(|_, this| table("/Prev 5", this));
    let original = open(nowhere).unwrap();
    assert_eq!(original.append(&turned(1)), Err(EditError::Damaged));
}

#[test]
fn an_older_part_may_be_the_one_that_says_it_is_encrypted() {
    let encryption = pdf::encryption(-1);
    let source = in_two_parts(|older, this| {
        let trailer = |rest: &str| format!("trailer\n<< /Size 4 /Root 1 0 R {rest} >>");
        let first = format!(
            "xref\n0 0\n{}\n",
            trailer(&format!("/Encrypt {encryption}"))
        );
        let second = trailer(&format!("/Prev {this}"));
        let position = this + first.len();
        assert!(older < this);
        format!("{first}xref\n0 0\n{second}\nstartxref\n{position}\n%%EOF\n")
    });
    let refused = open(source).unwrap_err();
    assert!(matches!(refused, EditError::Encrypted), "{refused:?}");
}

#[test]
fn absurd_numbers_are_damage() {
    for size in ["8388608", "4294967295"] {
        let source = String::from_utf8(nested()).unwrap();
        let source = source.replace("/Size 12", &format!("/Size {size}"));
        let original = open(source.into_bytes()).unwrap();
        assert!(original.needs_rewrite(&Changes::none(3)), "{size}");
        assert_eq!(
            sizes(&original.rewrite(&Changes::none(3)).unwrap()).len(),
            3
        );
    }
}

#[test]
fn objects_can_be_deep_inside_each_other() {
    for depth in [500, 5000, 100_000] {
        let deep = "[".repeat(depth) + &"]".repeat(depth);
        let source = file(
            &[
                (1, 0, "<< /Type /Catalog /Pages 2 0 R /Deep 4 0 R >>"),
                (2, 0, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
                (3, 0, "<< /Type /Page /Parent 2 0 R >>"),
                (4, 0, &deep),
            ],
            "/Size 5 /Root 1 0 R",
        );
        let [_, rewritten] = both(source, &turned(1));
        // hayro gives up at a depth of 512, and then so does Blatt.
        assert_eq!(everything(&rewritten).contains("[[[["), depth == 500);
    }
}

#[test]
fn objects_keep_their_generation() {
    let source = file(
        &[
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, 0, "<< /Type /Pages /Kids [3 5 R] /Count 1 >>"),
            (
                3,
                5,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 200] >>",
            ),
        ],
        "/Size 4 /Root 1 0 R",
    );
    let [appended, rewritten] = both(source, &turned(1));
    assert_eq!(sizes(&appended), [(200, 100)]);
    assert_eq!(sizes(&rewritten), [(200, 100)]);
    assert!(everything(&appended).contains("3 5 obj\n<</MediaBox"));
}

#[test]
fn a_file_keeps_its_description_and_the_first_part_of_its_id() {
    let source = file(
        &[
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, 0, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            (3, 0, "<< /Type /Page /Parent 2 0 R >>"),
            (
                4,
                0,
                "<< /Title (On \\(both\\) sides) /CreationDate (D:20261229120000-01'30') >>",
            ),
        ],
        "/Size 5 /Root 1 0 R /Info 4 0 R /ID [(first) (second)]",
    );
    let check = |file: &Arc<[u8]>| {
        let pdf = parse(file);
        let metadata = pdf.metadata();
        assert_eq!(metadata.title.as_deref(), Some(&b"On (both) sides"[..]));
        let created = metadata.creation_date.unwrap();
        assert_eq!((created.year, created.month, created.day), (2026, 12, 29));
        assert_eq!(
            (created.utc_offset_hour, created.utc_offset_minute),
            (-1, 30)
        );
    };
    for file in both(source.clone(), &turned(1)) {
        check(&file);
        let text = String::from_utf8_lossy(&file).into_owned();
        let id = text.rsplit("/ID[(first)").next().unwrap();
        assert_ne!(id.len(), text.len());
        assert!(!id.starts_with("(second)"));
    }
    // The table says nothing any more, so only hayro knows about the title.
    let damaged = String::from_utf8(source)
        .unwrap()
        .replace("startxref\n", "startxref\n9");
    let original = open(damaged.into_bytes()).unwrap();
    check(&original.rewrite(&turned(1)).unwrap());
}

#[test]
fn damaged_files_are_only_rewritten() {
    let good = String::from_utf8(nested()).unwrap();
    for damaged in [
        // Lost, as after a download that was interrupted.
        good[..good.find("xref").unwrap()].to_owned() + "trailer\n<< /Root 1 0 R >>",
        // Out of place, as after an edit with the wrong program.
        good.replacen("%PDF-1.4\n", "%PDF-1.4\n%123456789\n", 1),
        // Only a single entry is wrong.
        good.replacen("0000000009 00000 n", "0000000019 00000 n", 1),
    ] {
        let original = open(damaged.into_bytes()).unwrap();
        let changes = order(&[2, 1]);
        assert_eq!(original.append(&changes), Err(EditError::Damaged));
        assert!(original.needs_rewrite(&Changes::none(3)));
        let file = original.rewrite(&changes).unwrap();
        assert_eq!(sizes(&file), [(300, 100), (200, 100)]);
        // And then they are as good as any other.
        let repaired = open(file).unwrap();
        repaired.append(&order(&[1, 0])).unwrap();
    }
}

#[test]
fn locked_files_are_refused_without_their_password_in_any_state() {
    let locked = locked::FILES.iter().chain(&locked::SAME);
    for (_, file) in locked {
        assert_eq!(open(*file).unwrap_err(), EditError::WrongKey);
        // Without the way to its trailer, hayro has to look for it.
        let end = file
            .windows(9)
            .rposition(|text| text == b"startxref")
            .unwrap();
        let refused = open(file[..end].to_vec()).unwrap_err();
        assert!(matches!(
            refused,
            EditError::WrongKey | EditError::Unreadable
        ));
    }
}

#[test]
fn a_file_with_a_wrong_number_of_pages_is_not_saved() {
    let original = open(pages(3)).unwrap();
    let two = original.append(&order(&[0, 1])).unwrap();
    let wrong = EditError::WrongPageCount {
        expected: 3,
        found: 2,
    };
    assert_eq!(original.check(&Changes::none(3), &two), Err(wrong));
    assert_eq!(original.check(&order(&[2, 1]), &two), Ok(()));
    let cut: Arc<[u8]> = two[..200].into();
    let unreadable = original.check(&order(&[2, 1]), &cut);
    assert_eq!(unreadable, Err(EditError::Unreadable));
}

#[test]
fn guessed_pages_are_not_saved() {
    // Without a tree, hayro takes the note for a page as well, because it has contents.
    let source = file(
        &[
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (3, 0, "<< /Type /Page /Contents 5 0 R /Annots [4 0 R] >>"),
            (4, 0, "<< /Type /Annot /Subtype /Text /Contents (Note) >>"),
            (5, 0, &stream("0 0 50 50 re f")),
        ],
        "/Size 6 /Root 1 0 R",
    );
    let original = open(source.clone()).unwrap();
    assert_eq!(original.page_count(), 2);
    assert_eq!(
        original.rewrite(&Changes::none(2)),
        Err(EditError::NoPageTree)
    );
    assert_eq!(original.append(&order(&[1, 0])), Err(EditError::NoPageTree));

    // If all of them say that they are pages, that is good enough.
    let source = String::from_utf8(source)
        .unwrap()
        .replace("/Contents (Note)", "/Notes    (Note)");
    let original = open(source.into_bytes()).unwrap();
    assert_eq!(original.page_count(), 1);
    assert_eq!(
        sizes(&original.rewrite(&Changes::none(1)).unwrap()),
        [(595, 841)]
    );
}

#[test]
fn changes_have_to_fit_the_file() {
    let original = open(pages(2)).unwrap();
    let bad = [
        order(&[]),
        order(&[0, 2]),
        order(&[1, 1]),
        highlighted(&[]),
        highlighted(&[[10.0, 10.0, 10.0, 20.0]]),
        highlighted(&[[10.0, f32::NAN, 20.0, 20.0]]),
        highlighted(&[[0.0, 0.0, 1.0, 1.0], [10.0, 10.0, f32::INFINITY, 20.0]]),
    ];
    for changes in bad {
        let results = [original.append(&changes), original.rewrite(&changes)];
        for result in results {
            assert!(
                matches!(result, Err(EditError::InvalidChanges(_))),
                "{changes:?}"
            );
        }
    }
}

#[test]
fn signatures_are_told_from_fields_for_one() {
    let is_signed = |fields: &str, catalog: &str| {
        let form = format!("/AcroForm << /Fields [{fields}] /SigFlags 1 >> {catalog}");
        let catalog = format!("<< /Type /Catalog /Pages 2 0 R {form} >>");
        let objects = [
            (1, 0, catalog.as_str()),
            (2, 0, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            (3, 0, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>"),
            (4, 0, "<< /FT /Sig /T (empty) >>"),
            (5, 0, "<< /FT /Sig /T (signed) /V 6 0 R >>"),
            (
                6,
                0,
                "<< /Type /Sig /Filter /Adobe.PPKLite /Contents <00> >>",
            ),
            (7, 0, "<< /T (below) /FT /Sig /Kids [4 0 R 8 0 R 7 0 R] >>"),
            (8, 0, "<< /T (kid) /V 6 0 R >>"),
            (9, 0, "<< /FT /Tx /T (text) /V (Sig) >>"),
        ];
        let file = file(&objects, "/Size 10 /Root 1 0 R");
        open(file).unwrap().is_signed()
    };
    assert!(!is_signed("", "") && !is_signed("4 0 R 9 0 R", ""));
    assert!(is_signed("9 0 R 4 0 R 5 0 R", ""));
    // The kid has its kind from the field above, which also names itself.
    assert!(is_signed("7 0 R", ""));
    assert!(is_signed("", "/Perms << /DocMDP 6 0 R >>"));
    // That is by a program, not by a person.
    assert!(!is_signed("", "/Perms << /UR3 6 0 R >>"));
    assert!(!open(pages(1)).unwrap().is_signed());
}

#[test]
fn a_rewritten_file_says_everything_about_itself_that_it_has_said() {
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>";
    let info = "<< /Title (Own) /Trapped /False /Company (Of the author) /Banner 6 0 R >>";
    let written = |info: &str, end: &str| {
        let objects = [
            (1, 0, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, 0, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
            (3, 0, page),
            (4, 0, page),
            (5, 0, info),
            (6, 0, "(More)"),
        ];
        let original = open(file(&objects, &format!("/Size 7 /Root 1 0 R {end}"))).unwrap();
        let mut changes = Changes::none(2);
        changes.pages.remove(0);
        original.rewrite(&changes).unwrap()
    };
    // Nearly all files have it as an object of its own, but the standard does not ask for that.
    for new in [
        written(info, "/Info 5 0 R"),
        written("null", &format!("/Info {info}")),
    ] {
        let pdf = Pdf::new(Arc::new(new)).unwrap();
        let mut dicts = pdf.objects().into_iter().filter_map(Object::into_dict);
        let info = dicts.find(|dict| dict.contains_key("Title")).unwrap();
        for (key, text) in [
            ("Title", "Own"),
            ("Company", "Of the author"),
            ("Banner", "More"),
        ] {
            let value = info.get::<hayro_syntax::object::String<'_>>(key);
            assert_eq!(value.expect(key).as_bytes(), text.as_bytes());
        }
        assert!(info.contains_key("Trapped"));
    }
}
