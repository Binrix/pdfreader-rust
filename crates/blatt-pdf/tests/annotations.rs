//! Marks text, and changes markings that other programs have made.

use std::sync::Arc;

use blatt_pdf::{
    Annotation, Changes, EditError, Existing, Markup, MarkupKind, Original, PdfFile, Quad, Revised,
};
use blatt_render::{Renderer, Tile};
use blatt_render_hayro::HayroRenderer;
use blatt_testkit::backend::{pixel, render, whole_page};
use blatt_testkit::pdf::{self, PdfBuilder};
use hayro_syntax::Pdf;
use hayro_syntax::object::{Array, Dict, Name, Object};

const WHITE: [u8; 4] = [255; 4];
const YELLOW: [u8; 3] = [255, 230, 51];
const GREEN: [u8; 3] = [140, 235, 140];
const ALL: [MarkupKind; 4] = [
    MarkupKind::Highlight,
    MarkupKind::Underline,
    MarkupKind::StrikeOut,
    MarkupKind::Squiggly,
];

fn open(file: &Arc<[u8]>) -> Original {
    Original::open(&PdfFile::new(Arc::clone(file))).unwrap()
}

fn markup(kind: MarkupKind, areas: &[Quad], color: [u8; 3]) -> Annotation {
    let areas = areas.into();
    Annotation::Markup(Markup { kind, areas, color })
}

fn as_markup(existing: &Existing) -> &Markup {
    match &existing.annotation {
        Annotation::Markup(markup) => markup,
        other => panic!("{other:?}"),
    }
}

/// Changes the first page of a file in both ways, and checks the results.
fn both(file: &Arc<[u8]>, change: impl FnOnce(&mut blatt_pdf::Page)) -> [Arc<[u8]>; 2] {
    let original = open(file);
    let mut changes = Changes::none(original.page_count());
    change(&mut changes.pages[0]);
    let appended = original.append(&changes).unwrap();
    original.check(&changes, &appended).unwrap();
    [appended, original.rewrite(&changes).unwrap()]
}

/// Pixels per point, so that lines are wider than a few of them.
const SCALE: u16 = 3;

/// Draws the first page.
fn draw(file: &Arc<[u8]>) -> Tile {
    let renderer = HayroRenderer::new();
    let doc = renderer.open(&PdfFile::new(Arc::clone(file))).unwrap();
    render(&renderer, &doc, &whole_page(f32::from(SCALE)))
}

/// Returns the pixel at a point of the page.
fn at(tile: &Tile, x: u32, y: u32) -> [u8; 4] {
    pixel(tile, x * u32::from(SCALE), y * u32::from(SCALE))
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

/// A line of text that runs down to the right, 100 points long and 15 high.
fn tilted() -> Quad {
    let at = |x: f32, y: f32| [60.0 + 80.0 * x - 9.0 * y, 40.0 + 60.0 * x + 12.0 * y];
    Quad([at(0.0, 0.0), at(1.0, 0.0), at(0.0, 1.0), at(1.0, 1.0)])
}

/// One that runs upwards.
fn upwards() -> Quad {
    Quad([[20.0, 140.0], [20.0, 60.0], [35.0, 140.0], [35.0, 60.0]])
}

/// Returns whether a pixel at this point can be colored in part.
fn is_near_edge(quad: &Quad, x: f32, y: f32) -> bool {
    let is_in = quad.contains(x, y);
    let is_other = |dx: f32, dy: f32| quad.contains(x + dx, y + dy) != is_in;
    let near = [-0.4, -0.2, 0.2, 0.4].into_iter();
    near.into_iter()
        .any(|d| is_other(d, 0.0) || is_other(0.0, d))
}

#[test]
fn all_kinds_are_where_the_text_is_on_pages_of_any_kind() {
    let areas = [tilted(), upwards(), Quad::upright(80.0, 10.0, 180.0, 25.0)];
    for rotation in [0, 90, 180, 270] {
        let page = format!("/MediaBox [0 0 300 300] /CropBox [50 20 250 220] /Rotate {rotation}");
        let file = pdf::one_page(&page, "");
        for kind in ALL {
            let annotation = markup(kind, &areas, [200, 0, 0]);
            let Annotation::Markup(mark) = &annotation else {
                unreachable!()
            };
            let shapes = mark.shapes();
            for new in both(&file, |page| page.annotations.push(annotation.clone())) {
                let tile = draw(&new);
                let mut colored = 0;
                for (x, y) in (0..tile.height).flat_map(|y| (0..tile.width).map(move |x| (x, y))) {
                    let point = |pixel: u32| (pixel as f32 + 0.5) / f32::from(SCALE);
                    let (px, py) = (point(x), point(y));
                    let is_colored = pixel(&tile, x, y) != WHITE;
                    // The pieces of a wavy line are too short to compare them one by one.
                    let parts = match kind {
                        MarkupKind::Squiggly => &areas[..],
                        _ => &shapes[..],
                    };
                    let is_in = parts.iter().any(|part| part.contains(px, py));
                    let may_differ = is_in && kind == MarkupKind::Squiggly;
                    if is_colored != is_in && !may_differ {
                        let is_edge = parts.iter().any(|part| is_near_edge(part, px, py));
                        assert!(is_edge, "{kind:?} ({x}, {y}) {rotation}");
                    }
                    colored += usize::from(is_colored);
                }
                assert!(colored > 1000, "{kind:?} {colored}");
                // What the file says about it is what has been written.
                let found = open(&new).annotations(0);
                assert_eq!(found.len(), 1);
                let read = as_markup(&found[0]);
                assert_eq!((read.kind, read.color), (kind, [200, 0, 0]));
                for (read, written) in read.areas.iter().zip(&areas) {
                    let pairs = read.0.as_flattened().iter().zip(written.0.as_flattened());
                    let is_close = |(a, b): (&f32, &f32)| (a - b).abs() < 0.01;
                    assert!(
                        pairs.into_iter().all(is_close),
                        "{read:?} {written:?} {rotation}"
                    );
                }
            }
        }
    }
}

#[test]
fn lines_are_opaque_and_highlights_let_the_text_shine_through() {
    let file = pdf::one_page("/MediaBox [0 0 200 100]", "0 0 100 100 re f");
    let area = Quad::upright(10.0, 10.0, 190.0, 60.0);
    for (kind, y, on_black) in [
        (MarkupKind::Highlight, 30, [0, 0, 0]),
        (MarkupKind::Underline, 55, YELLOW),
        (MarkupKind::StrikeOut, 37, YELLOW),
    ] {
        for new in both(&file, |page| {
            page.annotations.push(markup(kind, &[area], YELLOW))
        }) {
            let tile = draw(&new);
            let [r, g, b] = on_black;
            assert_eq!(at(&tile, 50, y), [r, g, b, 255], "{kind:?}");
            let [r, g, b] = YELLOW;
            assert_eq!(at(&tile, 150, y), [r, g, b, 255], "{kind:?}");
        }
    }
}

#[test]
fn overlapping_lines_of_text_are_not_colored_twice() {
    let file = pdf::one_page("/MediaBox [0 0 200 100]", "");
    let areas = [
        Quad::upright(10.0, 10.0, 190.0, 40.0),
        Quad::upright(10.0, 30.0, 190.0, 60.0),
    ];
    let annotation = markup(MarkupKind::Highlight, &areas, YELLOW);
    for new in both(&file, |page| page.annotations.push(annotation)) {
        let tile = draw(&new);
        let [r, g, b] = YELLOW;
        for y in [20, 35, 50] {
            assert_eq!(at(&tile, 100, y), [r, g, b, 255]);
        }
    }
}

#[test]
fn nobody_is_named_in_a_new_annotation() {
    let file = pdf::one_page("/MediaBox [0 0 200 100]", "");
    let annotation = markup(MarkupKind::Highlight, &[tilted()], YELLOW);
    for new in both(&file, |page| page.annotations.push(annotation)) {
        let pdf = parse(&new);
        let list = pdf.pages()[0].raw().get::<Array<'_>>("Annots").unwrap();
        let annotation = list.iter::<Dict<'_>>().next().unwrap();
        let mut keys: Vec<String> = annotation.keys().map(|k| k.as_str().to_owned()).collect();
        keys.sort();
        assert_eq!(
            keys,
            ["AP", "C", "F", "P", "QuadPoints", "Rect", "Subtype", "Type"]
        );
    }
}

/// The places of the annotations in the list of [`commented`].
const HIGHLIGHT: usize = 1;
const STRIKE_OUT: usize = 6;
const INLINE: usize = 8;
const LOCKED: usize = 10;
/// How many there are.
const COUNT: usize = 11;

/// Two pages whose first one has all kinds of annotations, with words that nobody else has. A
/// second list of the same is on the other page if `is_shared`.
fn commented(is_shared: bool) -> Arc<[u8]> {
    let mut b = PdfBuilder::default();
    let tree = b.reserve();
    let [page, other, root, element] = [0; 4].map(|_| b.reserve());
    let ids: Vec<u32> = (0..COUNT).map(|_| b.reserve()).collect();
    let id = |index: usize| format!("{} 0 R", ids[index]);
    let area = |top: u32| {
        let (low, high) = (180 - top, 200 - top);
        format!("/Rect [10 {low} 110 {high}] /QuadPoints [10 {high} 110 {high} 10 {low} 110 {low}]")
    };
    let picture = |b: &mut PdfBuilder, what: &str| {
        b.add_stream_with(
            "/Type /XObject /Subtype /Form /BBox [10 0 110 200]",
            format!("0 1 1 rg 10 0 100 200 re f % {what}"),
        )
    };
    let drawing = picture(&mut b, "drawing1");
    b.set(
        ids[0],
        "<< /Subtype /Link /Rect [0 0 9 9] /A << /S /URI /URI (kept0) >> >>",
    );
    b.set(
        ids[HIGHLIGHT],
        format!(
            "<< /Type /Annot /Subtype /Highlight {} /C [1 1 0] /P {page} 0 R /T (author1) \
             /Contents (comment1) /RC (<p>rich1</p>) /NM (name1) /Popup {} /StructParent 1 \
             /AP << /N {drawing} 0 R >> >>",
            area(10),
            id(2)
        ),
    );
    let window = |parent: usize, word: &str| {
        let parent = id(parent);
        format!("<< /Subtype /Popup /Rect [0 0 9 9] /Parent {parent} /Contents ({word}) >>")
    };
    b.set(ids[2], window(HIGHLIGHT, "comment1"));
    let answer = |to: usize, more: &str| {
        let to = id(to);
        format!("<< /Subtype /Text /Rect [0 0 9 9] /IRT {to} {more} >>")
    };
    // A word in Unicode: “answer1”.
    let unicode = "/Contents <FEFF0061006E007300770065007200310021>";
    b.set(
        ids[3],
        answer(HIGHLIGHT, &format!("{unicode} /Popup {}", id(4))),
    );
    b.set(ids[4], window(3, "window1"));
    b.set(ids[5], answer(3, "/Contents (again1)"));
    // Text that is to be replaced by another one, the way Acrobat says it.
    b.set(
        ids[STRIKE_OUT],
        format!(
            "<< /Subtype /StrikeOut {} /IRT {} /RT /Group /C [0.5] >>",
            area(40),
            id(7)
        ),
    );
    b.set(
        ids[7],
        "<< /Subtype /Caret /Rect [0 0 9 9] /Contents (replace2) >>",
    );
    b.set(
        ids[9],
        format!(
            "<< /Subtype /Highlight {} /F 2 /Contents (kept9) >>",
            area(90)
        ),
    );
    b.set(
        ids[LOCKED],
        format!(
            "<< /Subtype /Squiggly {} /F 132 /C [0 1 1 0] /Contents (kept10) >>",
            area(120)
        ),
    );
    let inline = format!(
        "<< /Subtype /Underline {} /CA 0.5 /C [0 0 1] /RC (<body><p>rich3</p></body>) >>",
        area(70)
    );
    let list = |index: usize| match index {
        INLINE => inline.clone(),
        _ => id(index),
    };
    let list: Vec<String> = (0..COUNT).map(list).collect();
    let list = list.join(" ");
    let size = "/Type /Page /MediaBox [0 0 200 200]";
    b.set(
        page,
        format!("<< {size} /Parent {tree} 0 R /StructParents 0 /Annots [{list}] >>"),
    );
    let shared = if is_shared {
        id(HIGHLIGHT)
    } else {
        String::new()
    };
    b.set(
        other,
        format!("<< {size} /Parent {tree} 0 R /Annots [{shared}] >>"),
    );
    b.set(
        root,
        format!("<< /K {element} 0 R /ParentTree << /Nums [1 {element} 0 R] >> >>"),
    );
    b.set(
        element,
        format!(
            "<< /S /Annot /Alt (alt1) /P {root} 0 R /K << /Type /OBJR /Pg {page} 0 R /Obj {} >> >>",
            id(HIGHLIGHT)
        ),
    );
    b.finish(tree, &[page, other], &format!("/StructTreeRoot {root} 0 R"))
}

/// Words that go with each of the markings.
const WITH_HIGHLIGHT: [&str; 9] = [
    "author1", "comment1", "rich1", "name1", "drawing1", "answer1", "window1", "again1", "alt1",
];
const WITH_STRIKE_OUT: [&str; 1] = ["replace2"];
const WITH_INLINE: [&str; 1] = ["rich3"];
const KEPT: [&str; 3] = ["kept0", "kept9", "kept10"];

/// Returns which of the words are in a file. Those in Unicode count as well.
fn found<'a>(file: &Arc<[u8]>, words: &[&'a str]) -> Vec<&'a str> {
    let text = everything(file);
    let hexadecimal =
        |word: &str| -> String { word.bytes().map(|byte| format!("00{byte:02X}")).collect() };
    let is_in = |word: &&&str| {
        let spread: String = word.chars().flat_map(|c| ['\0', c]).collect();
        text.contains(**word)
            || text.contains(&hexadecimal(word))
            || text.contains(&spread)
            || text.contains(&format!("{:?}", spread).replace('"', ""))
    };
    words.iter().filter(is_in).copied().collect()
}

#[test]
fn markings_of_other_programs_are_read() {
    let file = commented(false);
    let all = open(&file).annotations(0);
    let places: Vec<usize> = all.iter().map(|existing| existing.index).collect();
    // The hidden one is not among them.
    assert_eq!(places, [HIGHLIGHT, STRIKE_OUT, INLINE, LOCKED]);
    let [highlight, strike_out, inline, locked] = &all[..] else {
        unreachable!();
    };
    let looks = |existing| {
        let Markup { kind, areas, color } = as_markup(existing);
        (*kind, areas[0], *color)
    };
    let area = |top: f32| Quad::upright(10.0, top, 110.0, top + 20.0);
    let yellow = [255, 255, 0];
    assert_eq!(
        looks(highlight),
        (MarkupKind::Highlight, area(10.0), yellow)
    );
    assert_eq!(
        looks(strike_out),
        (MarkupKind::StrikeOut, area(40.0), [128; 3])
    );
    assert_eq!(
        looks(inline),
        (MarkupKind::Underline, area(70.0), [0, 0, 255])
    );
    assert_eq!(
        looks(locked),
        (MarkupKind::Squiggly, area(120.0), [255, 0, 0])
    );
    assert_eq!((highlight.opacity, inline.opacity), (1.0, 0.5));
    assert_eq!((highlight.is_drawn, inline.is_drawn), (true, false));
    assert_eq!((highlight.is_locked, locked.is_locked), (false, true));

    assert_eq!(
        highlight.comments,
        ["comment1", "answer1!", "window1", "again1"]
    );
    assert_eq!(highlight.group, [1, 2, 3, 4, 5]);
    // One with the sign for a new text, which has the comment.
    assert_eq!(strike_out.comments, ["replace2"]);
    assert_eq!(strike_out.group, [6, 7]);
    assert_eq!(inline.comments, ["rich3"]);
    assert_eq!((locked.comments.len(), &locked.group[..]), (1, &[10][..]));

    let original = open(&file);
    assert!(original.annotations(1).is_empty() && original.annotations(9).is_empty());
}

#[test]
fn nothing_is_left_of_a_deleted_annotation() {
    let file = commented(false);
    let all = [&WITH_HIGHLIGHT[..], &WITH_STRIKE_OUT, &WITH_INLINE, &KEPT].concat();
    assert_eq!(found(&file, &all), all, "all of it is there before");
    let original = open(&file);
    for (index, words) in [
        (HIGHLIGHT, &WITH_HIGHLIGHT[..]),
        (STRIKE_OUT, &WITH_STRIKE_OUT),
        (INLINE, &WITH_INLINE),
    ] {
        let mut changes = Changes::none(2);
        changes.pages[0].revised.insert(index, Revised::Deleted);
        assert!(original.needs_rewrite(&changes));
        let group = original.annotations(0);
        let group = &group.iter().find(|e| e.index == index).unwrap().group;
        let left = all.iter().filter(|word| !words.contains(word));
        let left: Vec<&str> = left.copied().collect();
        // Alone, on a page that turns, that moves, and with another page that goes.
        for way in 0..4 {
            let mut changes = changes.clone();
            match way {
                1 => changes.pages[0].quarter_turns = 1,
                2 => changes.pages.reverse(),
                3 => drop(changes.pages.pop()),
                _ => {}
            }
            let written = original.rewrite(&changes).unwrap();
            assert_eq!(found(&written, &all), left, "{index} {way}");
            // What is shown until it is saved.
            let shown = original.append(&changes).unwrap();
            for file in [written, shown] {
                let page = usize::from(way == 2);
                let list = parse(&file);
                let list = list.pages()[page].raw().get::<Array<'_>>("Annots").unwrap();
                assert_eq!(
                    list.raw_iter().count(),
                    COUNT - group.len(),
                    "{index} {way}"
                );
                let places = open(&file).annotations(page).len();
                assert_eq!(places, 3, "{index} {way}");
            }
        }
    }
}

#[test]
fn a_page_without_annotations_has_no_list_of_them() {
    let area = "/Rect [10 10 90 30] /QuadPoints [10 30 90 30 10 10 90 10]";
    let page = format!("/MediaBox [0 0 100 100] /Annots [<< /Subtype /Highlight {area} >>]");
    let file = pdf::one_page(&page, "");
    for new in both(&file, |page| {
        page.revised.insert(0, Revised::Deleted);
    }) {
        assert!(!parse(&new).pages()[0].raw().contains_key("Annots"));
    }
}

#[test]
fn an_annotation_on_two_pages_stays_on_the_other_one() {
    let original = open(&commented(true));
    let mut changes = Changes::none(2);
    changes.pages[0].revised.insert(HIGHLIGHT, Revised::Deleted);
    let new = original.rewrite(&changes).unwrap();
    let again = open(&new);
    assert_eq!(
        (again.annotations(0).len(), again.annotations(1).len()),
        (3, 1)
    );
    assert_eq!(found(&new, &["comment1", "drawing1"]).len(), 2);
}

#[test]
fn another_color_changes_nothing_else() {
    let file = commented(false);
    let words = [&WITH_HIGHLIGHT[..], &WITH_STRIKE_OUT, &WITH_INLINE, &KEPT].concat();
    let before = open(&file).annotations(0);
    for (index, y) in [(HIGHLIGHT, 20), (STRIKE_OUT, 51), (INLINE, 88)] {
        let place = before.iter().position(|e| e.index == index).unwrap();
        let recolored = Revised::Recolored(GREEN);
        let mut changes = Changes::none(2);
        changes.pages[0].revised.insert(index, recolored);
        assert!(!open(&file).needs_rewrite(&changes));
        for new in both(&file, |page| {
            page.revised.insert(index, recolored);
        }) {
            let after = open(&new).annotations(0);
            assert_eq!(after.len(), before.len());
            for (i, (old, new)) in before.iter().zip(&after).enumerate() {
                let expected = Existing {
                    annotation: old.annotation.in_color(if i == place {
                        GREEN
                    } else {
                        as_markup(old).color
                    }),
                    is_drawn: old.is_drawn || i == place,
                    ..old.clone()
                };
                assert_eq!(*new, expected);
            }
            // The old picture goes, and everything that somebody has written stays.
            let is_rewritten = !new.starts_with(&file);
            let kept = words
                .iter()
                .filter(|word| !(index == HIGHLIGHT && is_rewritten && **word == "drawing1"));
            let kept: Vec<&str> = kept.copied().collect();
            assert_eq!(found(&new, &words), kept, "{index}");
            let [r, g, b] = GREEN;
            // The inline one is only half opaque.
            let half = |share: u8| (f32::from(share) / 2.0 + 127.5).round() as u8;
            let color = match index {
                INLINE => [half(r), half(g), half(b), 255],
                _ => [r, g, b, 255],
            };
            let shown = at(&draw(&new), 60, y);
            let is_close = shown.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 2);
            assert!(is_close, "{index}: {shown:?} instead of {color:?}");
        }
    }
}

#[test]
fn several_changes_fit_on_one_page() {
    let original = open(&commented(false));
    let mut changes = Changes::none(2);
    let page = &mut changes.pages[0];
    page.revised.insert(HIGHLIGHT, Revised::Deleted);
    // It goes along with the one above, whatever else is to become of it.
    page.revised.insert(INLINE, Revised::Recolored(GREEN));
    page.annotations = vec![
        markup(MarkupKind::Highlight, &[tilted()], YELLOW),
        markup(MarkupKind::Underline, &[tilted()], GREEN),
    ];
    for file in [
        original.append(&changes).unwrap(),
        original.rewrite(&changes).unwrap(),
    ] {
        let all = open(&file).annotations(0);
        let looks: Vec<_> = all
            .iter()
            .map(|e| (as_markup(e).kind, as_markup(e).color))
            .collect();
        assert_eq!(
            looks,
            [
                (MarkupKind::StrikeOut, [128; 3]),
                (MarkupKind::Underline, GREEN),
                (MarkupKind::Squiggly, [255, 0, 0]),
                (MarkupKind::Highlight, YELLOW),
                (MarkupKind::Underline, GREEN),
            ]
        );
    }
}

#[test]
fn changes_have_to_fit_the_annotations() {
    let original = open(&commented(false));
    for (index, revised) in [
        (COUNT, Revised::Deleted),
        (COUNT, Revised::Recolored(GREEN)),
        // The link.
        (0, Revised::Recolored(GREEN)),
    ] {
        let mut changes = Changes::none(2);
        changes.pages[0].revised.insert(index, revised);
        for result in [original.append(&changes), original.rewrite(&changes)] {
            assert!(
                matches!(result, Err(EditError::InvalidChanges(_))),
                "{index}"
            );
        }
    }
    let nowhere = Quad::upright(5.0, 5.0, 5.0, 9.0);
    for areas in [&[][..], &[nowhere]] {
        let mut changes = Changes::none(2);
        changes.pages[0].annotations = vec![markup(MarkupKind::Underline, areas, GREEN)];
        let result = original.append(&changes);
        assert!(matches!(result, Err(EditError::InvalidChanges(_))));
    }
}

#[test]
fn undone_changes_leave_the_original() {
    let file = commented(false);
    let original = open(&file);
    assert!(Arc::ptr_eq(
        &original.append(&Changes::none(2)).unwrap(),
        &file
    ));
    // The same changes always give the same file.
    let mut changes = Changes::none(2);
    changes.pages[0]
        .revised
        .insert(INLINE, Revised::Recolored(GREEN));
    changes.pages[0].revised.insert(HIGHLIGHT, Revised::Deleted);
    let written = original.rewrite(&changes).unwrap();
    assert_eq!(written, original.rewrite(&changes).unwrap());
    let names = parse(&written);
    let list = names.pages()[0].raw().get::<Array<'_>>("Annots").unwrap();
    let kinds = list
        .iter::<Dict<'_>>()
        .filter_map(|a| a.get::<Name<'_>>("Subtype"));
    let kinds: Vec<String> = kinds.map(|kind| kind.as_str().to_owned()).collect();
    assert_eq!(
        kinds,
        [
            "Link",
            "StrikeOut",
            "Caret",
            "Underline",
            "Highlight",
            "Squiggly"
        ]
    );
}
