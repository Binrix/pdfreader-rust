//! Puts notes on pages, and changes those that other programs have made, together with comments on
//! markings.

mod common;

use std::sync::Arc;

use blatt_pdf::{
    Annotation, Changes, Edit, EditError, Existing, Layer, MAX_TEXT, Markup, MarkupKind, Note,
    Quad, Revised, Undrawn, undrawn,
};
use blatt_testkit::backend::pixel;
use blatt_testkit::discussion::{self, BARE_HIGHLIGHT, BARE_NOTE, HIGHLIGHT, NOTE, STRIKE_OUT};
use blatt_testkit::pdf;
use common::{GREEN, SCALE, WHITE, YELLOW, at, both, draw, found, open, parse};
use hayro_syntax::object::{Array, Dict, Name, Rect};

fn note(place: [f32; 2], text: &str) -> Annotation {
    Annotation::Note(Note::new(place, YELLOW, text))
}

fn as_note(existing: &Existing) -> &Note {
    match &existing.annotation {
        Annotation::Note(note) => note,
        other => panic!("{other:?}"),
    }
}

/// Returns the annotation at a place in the list of the first page.
fn annotation(file: &Arc<[u8]>, index: usize) -> Existing {
    let all = open(file).annotations(0);
    all.into_iter().find(|e| e.index == index).unwrap()
}

fn is_close(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

fn edit(edit: Edit) -> Revised {
    Revised::Edited(edit)
}

/// Returns the color of a point between the edges of what `layers` say, on white paper, or `None`
/// if an edge is so close that the pixel there can be a mixture.
fn color_at(layers: &[Layer], x: f32, y: f32) -> Option<[u8; 4]> {
    let mut color = WHITE;
    for layer in layers {
        let is_in = |x, y| layer.shapes.iter().any(|shape| shape.contains(x, y));
        let inside = is_in(x, y);
        let near = [-0.3, -0.15, 0.15, 0.3];
        let is_edge = |dx, dy| is_in(x + dx, y + dy) != inside;
        if near
            .iter()
            .any(|&d| is_edge(d, 0.0) || is_edge(0.0, d) || is_edge(d, d) || is_edge(d, -d))
        {
            return None;
        }
        if inside {
            let [r, g, b] = layer.color;
            color = [r, g, b, 255];
        }
    }
    Some(color)
}

#[test]
fn notes_are_where_they_belong_on_pages_of_any_kind() {
    for rotation in [0, 90, 180, 270] {
        let page = format!("/MediaBox [0 0 300 300] /CropBox [50 20 250 180] /Rotate {rotation}");
        let file = pdf::one_page(&page, "");
        let written = [note([30.5, 40.25], "first"), note([120.0, 100.0], "second")];
        let layers = written.each_ref().map(|note| note.layers(0));
        let areas = written.each_ref().map(|note| note.bounds().unwrap());
        for new in both(&file, |page| page.annotations.extend(written.clone())) {
            let tile = draw(&new);
            let mut compared = [0; 2];
            for (x, y) in (0..tile.height).flat_map(|y| (0..tile.width).map(move |x| (x, y))) {
                let point = |pixel: u32| (pixel as f32 + 0.5) / f32::from(SCALE);
                let (px, py) = (point(x), point(y));
                // The notes do not overlap.
                let is_near = |[x0, y0, x1, y1]: &[f32; 4]| {
                    (x0 - 1.0..x1 + 1.0).contains(&px) && (y0 - 1.0..y1 + 1.0).contains(&py)
                };
                let expected = match areas.iter().position(is_near) {
                    Some(nth) => color_at(&layers[nth], px, py),
                    None => Some(WHITE),
                };
                let Some(expected) = expected else {
                    continue;
                };
                assert_eq!(pixel(&tile, x, y), expected, "({x}, {y}) {rotation}");
                compared[usize::from(expected != WHITE)] += 1;
            }
            assert!(compared[1] > 2 * 1500, "{compared:?}");

            let found = open(&new).annotations(0);
            for (read, written) in found.iter().zip(&written) {
                let (read, Annotation::Note(written)) = (as_note(read), written) else {
                    unreachable!();
                };
                assert!(is_close(&read.place, &written.place) && is_close(&read.size, &[20.0; 2]));
                assert_eq!((&read.text, read.color), (&written.text, YELLOW));
            }
            assert_eq!(found.len(), 2);
        }
    }
}

#[test]
fn a_note_stands_upright_on_a_page_that_is_turned_with_it() {
    let file = discussion::file("/Rotate 90");
    let line = Note::line_color(YELLOW);
    let line = [line[0], line[1], line[2], 255];
    for quarter_turns in 0..4 {
        // A new one, and one that has had no picture until now.
        let same = edit(Edit::recolored(YELLOW));
        for new in both(&file, |page| {
            page.quarter_turns = quarter_turns;
            page.annotations.push(note([240.0, 220.0], "new"));
            page.revised.insert(BARE_NOTE, same);
        }) {
            // As the file says it now, which is how the page is shown.
            let places = open(&new).annotations(0);
            let yellow = places.iter().filter(|e| e.annotation.color() == YELLOW);
            let notes = yellow.filter(|e| matches!(e.annotation, Annotation::Note(_)));
            let notes: Vec<_> = notes.map(as_note).collect();
            assert_eq!(notes.len(), 2);
            let tile = draw(&new);
            for note in notes {
                let [x, y] = note.place;
                // The left one of the dots, and nothing where it would be on its side.
                let pixel_at = |dx: f32, dy: f32| {
                    let on_tile = |side: f32| (side * f32::from(SCALE)) as u32;
                    pixel(&tile, on_tile(x + dx), on_tile(y + dy))
                };
                assert_eq!(pixel_at(5.6, 8.8), line, "{quarter_turns}");
                assert_ne!(pixel_at(8.8, 5.6), line, "{quarter_turns}");
            }
        }
    }
}

#[test]
fn every_text_comes_back_as_it_was() {
    let file = pdf::one_page("/MediaBox [0 0 200 100]", "");
    let long = "Grüße\n".repeat(1000);
    for text in [
        "One line",
        "Two\nlines (with \\brackets\\)",
        "Ä ö ß € – “”",
        "Ελληνικά, 漢字, العربية, 🙂👩‍🚀",
        "þÿ",
        long.trim(),
    ] {
        let marking = Markup {
            text: text.into(),
            ..Markup::new(
                MarkupKind::Highlight,
                [Quad::upright(9.0, 9.0, 60.0, 20.0)],
                GREEN,
            )
        };
        for written in [note([20.0, 20.0], text), Annotation::Markup(marking)] {
            for new in both(&file, |page| page.annotations.push(written.clone())) {
                let [read] = &open(&new).annotations(0)[..] else {
                    panic!("one annotation");
                };
                assert_eq!(&**read.annotation.text(), text);
                assert!(read.is_drawn && !read.is_locked && !read.is_text_locked);
                assert_eq!((&*read.author, read.answers.len()), ("", 0));
                // Once more, and then away with it.
                let index = read.index;
                let last = [edit(Edit::rewritten("Other ü")), edit(Edit::rewritten(""))];
                for (revised, expected) in last.into_iter().zip(["Other ü", ""]) {
                    for new in both(&new, |page| drop(page.revised.insert(index, revised))) {
                        let text = Arc::clone(annotation(&new, index).annotation.text());
                        assert_eq!(&*text, expected);
                    }
                }
            }
        }
    }
}

#[test]
fn a_text_without_end_is_cut_and_cannot_be_changed() {
    let file = pdf::one_page("/MediaBox [0 0 200 100]", "");
    for letter in ["x", "ü", "🙂"] {
        for (count, is_whole) in [(MAX_TEXT, true), (MAX_TEXT + 1, false), (100_000, false)] {
            let written = note([9.0; 2], &letter.repeat(count));
            let [new, _] = both(&file, |page| page.annotations.push(written));
            let read = annotation(&new, 0);
            assert_eq!(read.is_text_locked, !is_whole, "{letter} {count}");
            let text = read.annotation.text();
            assert_eq!(text.ends_with(" …"), !is_whole);
            assert_eq!(text.matches(letter).count(), MAX_TEXT.min(count));
        }
    }
}

#[test]
fn nobody_is_named_in_a_new_note() {
    let file = pdf::one_page("/MediaBox [0 0 200 100]", "");
    let keys = [
        "AP", "C", "Contents", "F", "Name", "P", "Rect", "Subtype", "Type",
    ];
    for (text, expected) in [
        ("Text", &keys[..]),
        ("", &[&keys[..2], &keys[3..]].concat()),
    ] {
        for new in both(&file, |page| page.annotations.push(note([9.0; 2], text))) {
            let pdf = parse(&new);
            let list = pdf.pages()[0].raw().get::<Array<'_>>("Annots").unwrap();
            let annotation = list.iter::<Dict<'_>>().next().unwrap();
            let mut keys: Vec<String> = annotation.keys().map(|k| k.as_str().to_owned()).collect();
            keys.sort();
            assert_eq!(keys, expected);
        }
    }
}

/// All words of the file, in the groups that go together.
fn all_words() -> Vec<&'static str> {
    [
        &discussion::NOTE_WORDS[..],
        &discussion::ANSWER_WORDS,
        &discussion::BARE_WORDS,
        &discussion::HIGHLIGHT_WORDS,
        &discussion::STRIKE_OUT_WORDS,
        &discussion::OTHER_WORDS,
    ]
    .concat()
}

/// Returns all words but these.
fn without(words: &[&str]) -> Vec<&'static str> {
    let all = all_words().into_iter();
    all.filter(|word| !words.contains(word)).collect()
}

#[test]
fn notes_and_comments_of_acrobat_are_read_as_a_whole() {
    let file = discussion::file("");
    assert_eq!(
        found(&file, &all_words()),
        all_words(),
        "all of it is there"
    );
    let all = open(&file).annotations(0);
    let places: Vec<usize> = all.iter().map(|existing| existing.index).collect();
    // Neither answers nor the hidden one.
    let expected = [
        NOTE,
        BARE_NOTE,
        HIGHLIGHT,
        STRIKE_OUT,
        discussion::LOCKED_NOTE,
        discussion::LOCKED_TEXT,
        BARE_HIGHLIGHT,
    ];
    assert_eq!(places, expected);

    let first = &all[0];
    assert_eq!(&*as_note(first).text, "First note1\nSecond line");
    assert_eq!(
        (as_note(first).place, as_note(first).size),
        ([40.0, 76.0], [24.0; 2])
    );
    assert_eq!(
        (as_note(first).color, &*first.author),
        ([0, 255, 255], "Anna")
    );
    let answers: Vec<_> = first
        .answers
        .iter()
        .map(|a| (&*a.author, &*a.text, a.is_in_window))
        .collect();
    let expected = [
        ("", "window1", true),
        ("Ben", "answer3", false),
        ("", "window4", false),
        ("Anna", "Accepted5", false),
    ];
    assert_eq!(answers, expected);
    assert_eq!(*first.group, [1, 2, 3, 4, 5]);
    assert!(first.is_drawn && !first.is_locked && !first.is_text_locked);

    // Only the corner counts of an area without a picture.
    let bare = &all[1];
    assert_eq!(&*as_note(bare).text, "Grün6 – 漢字 🙂");
    assert_eq!(
        (as_note(bare).place, as_note(bare).size),
        ([100.0, 76.0], [20.0; 2])
    );
    assert_eq!((as_note(bare).color, bare.is_drawn), (YELLOW, false));

    let comments = |nth: usize| -> Vec<&str> { all[nth].comments().collect() };
    assert_eq!(comments(2), ["comment7", "window8", "answer9"]);
    assert_eq!(comments(3), ["replacement11"]);
    let locks = |nth: usize| (all[nth].is_locked, all[nth].is_text_locked);
    assert_eq!(
        [2, 3, 4, 5].map(locks),
        [(false, false), (false, true), (true, false), (false, true)]
    );
    assert_eq!(all[6].annotation.color(), YELLOW);
    // The same for somebody who only wants to read.
    assert_eq!(blatt_pdf::annotations(&parse(&file), 0), all);
}

/// Changes the first page in both ways and together with what else can be done to pages. Returns the
/// rewritten files, and which page it is in them.
fn in_all_ways(file: &Arc<[u8]>, index: usize, revised: &Revised) -> Vec<(Arc<[u8]>, usize)> {
    let original = open(file);
    let ways = (0..4).map(|way| {
        let mut changes = Changes::none(2);
        changes.pages[0].revised.insert(index, revised.clone());
        match way {
            1 => changes.pages[0].quarter_turns = 1,
            2 => changes.pages.reverse(),
            3 => drop(changes.pages.pop()),
            _ => {}
        }
        // What is shown until it is saved says the same.
        let page = usize::from(way == 2);
        let written = original.rewrite(&changes).unwrap();
        let shown = original.append(&changes).unwrap();
        let [written_, shown] = [&written, &shown].map(|file| open(file).annotations(page));
        let texts = |all: Vec<Existing>| -> Vec<Annotation> {
            all.into_iter()
                .map(|existing| existing.annotation)
                .collect()
        };
        assert_eq!(texts(written_), texts(shown), "{index} {way}");
        (written, page)
    });
    ways.collect()
}

#[test]
fn nothing_is_left_of_an_old_text() {
    let file = discussion::file("");
    for (index, gone) in [
        // Its picture can have the text as well. The answers stay.
        (
            NOTE,
            &[&discussion::NOTE_WORDS[..], &["drawing1"]].concat()[..],
        ),
        (BARE_NOTE, &discussion::BARE_WORDS),
        (HIGHLIGHT, &["comment7", "window8"]),
    ] {
        for text in ["new20 ü", ""] {
            let revised = edit(Edit::rewritten(text));
            let mut changes = Changes::none(2);
            changes.pages[0].revised.insert(index, revised.clone());
            assert!(open(&file).needs_rewrite(&changes));
            for (new, page) in in_all_ways(&file, index, &revised) {
                assert_eq!(found(&new, &all_words()), without(gone), "{index}");
                let all = open(&new).annotations(page);
                // What draws it has been missing until now, or is another one.
                assert!(found(&new, &["drawing1"]).is_empty() || index != NOTE);
                let changed = all.iter().find(|e| &**e.annotation.text() == text).unwrap();
                assert!(changed.is_drawn && all.len() == 7);
                if index == NOTE {
                    assert_eq!(&*changed.author, "Anna");
                    let answers = changed.answers.iter().map(|a| &*a.text);
                    assert!(answers.eq(["answer3", "window4", "Accepted5"]));
                }
            }
        }
    }
}

#[test]
fn nothing_is_left_of_a_deleted_note() {
    let file = discussion::file("");
    for (index, gone) in [
        (
            NOTE,
            &[discussion::NOTE_WORDS, discussion::ANSWER_WORDS].concat()[..],
        ),
        (BARE_NOTE, &discussion::BARE_WORDS),
        (HIGHLIGHT, &discussion::HIGHLIGHT_WORDS),
        (STRIKE_OUT, &discussion::STRIKE_OUT_WORDS),
    ] {
        for (new, page) in in_all_ways(&file, index, &Revised::Deleted) {
            assert_eq!(found(&new, &all_words()), without(gone), "{index}");
            assert_eq!(open(&new).annotations(page).len(), 6);
        }
    }
}

/// Returns the area of an annotation in the coordinates of its page.
fn rect(file: &Arc<[u8]>, index: usize) -> [f32; 4] {
    let pdf = parse(file);
    let list = pdf.pages()[0].raw().get::<Array<'_>>("Annots").unwrap();
    let annotation = list.iter::<Dict<'_>>().nth(index).unwrap();
    let Rect { x0, y0, x1, y1 } = annotation.get::<Rect>("Rect").unwrap();
    [x0, y0, x1, y1].map(|side| side as f32)
}

#[test]
fn a_note_moves_with_its_window_and_keeps_everything_else() {
    for (entries, moved) in [
        ("", [10.0, 20.0]),
        ("/Rotate 90", [20.0, -10.0]),
        ("/Rotate 180", [-10.0, -20.0]),
        ("/Rotate 270", [-20.0, 10.0]),
    ] {
        let file = discussion::file(entries);
        for index in [NOTE, BARE_NOTE] {
            let old = annotation(&file, index);
            let [x, y] = as_note(&old).place;
            // Right by 10 and up by 20 in the coordinates of the page.
            let place = [x + moved[0], y - moved[1]];
            let revised = edit(Edit::moved(place));
            let mut changes = Changes::none(2);
            changes.pages[0].revised.insert(index, revised.clone());
            assert!(!open(&file).needs_rewrite(&changes), "nothing is lost");
            for new in both(&file, |page| drop(page.revised.insert(index, revised))) {
                let after = annotation(&new, index);
                let expected = Existing {
                    annotation: old.annotation.edited(&Edit::moved(place)),
                    is_drawn: true,
                    ..old.clone()
                };
                assert!(
                    is_close(&as_note(&after).place, &place),
                    "{entries} {index}"
                );
                let after = Existing {
                    annotation: after.annotation.edited(&Edit::moved(place)),
                    ..after
                };
                assert_eq!(after, expected);
                assert_eq!(found(&new, &all_words()), all_words());

                let (left, bottom) = match index {
                    NOTE => (50.0, 320.0),
                    _ => (110.0, 324.0),
                };
                let size = as_note(&old).size;
                let [x0, y0, x1, y1] = rect(&new, index);
                assert!(
                    is_close(
                        &[x0, y0, x1 - x0, y1 - y0],
                        &[left, bottom, size[0], size[1]]
                    ),
                    "{entries} {index} {:?}",
                    rect(&new, index)
                );
                if index == NOTE {
                    assert!(is_close(&rect(&new, 2), &[310.0, 270.0, 490.0, 370.0]));
                    // Its own picture is there now, and not where it was.
                    let tile = draw(&new);
                    let center = |place: [f32; 2]| place.map(|side| (side + 12.0) as u32);
                    let [x, y] = center(place);
                    assert_eq!(at(&tile, x, y), [0, 255, 255, 255], "{entries}");
                }
            }
        }
    }
}

#[test]
fn a_note_can_change_in_all_ways_at_once() {
    let file = discussion::file("");
    let all = Edit {
        color: Some(GREEN),
        text: Some("new20".into()),
        place: Some([200.0, 50.0]),
    };
    for index in [NOTE, BARE_NOTE] {
        let revised = edit(all.clone());
        for new in both(&file, |page| drop(page.revised.insert(index, revised))) {
            let after = annotation(&new, index);
            let after = as_note(&after);
            assert_eq!((after.color, &*after.text), (GREEN, "new20"));
            assert!(is_close(&after.place, &[200.0, 50.0]));
            let size = after.size[0] as u32;
            let [r, g, b] = GREEN;
            assert_eq!(
                at(&draw(&new), 200 + size / 4, 50 + size / 4),
                [r, g, b, 255]
            );
        }
    }
}

/// Returns what is missing in the picture of the first page.
fn missing(file: &Arc<[u8]>) -> Vec<Undrawn> {
    undrawn(&parse(file).pages()[0])
}

#[test]
fn what_has_no_picture_gets_one_only_to_be_shown() {
    for rotation in [0, 90, 180, 270] {
        let file = discussion::file(&format!("/Rotate {rotation}"));
        let bare = [
            BARE_NOTE,
            BARE_HIGHLIGHT,
            discussion::LOCKED_NOTE,
            discussion::LOCKED_TEXT,
        ];
        let mut expected = bare.map(|index| (index, annotation(&file, index).annotation));
        expected.sort_by_key(|(index, _)| *index);
        // Without the hidden one, and without answers.
        let layers: Vec<_> = missing(&file)
            .into_iter()
            .map(|u| (u.layers, u.opacity))
            .collect();
        // The strikeout and the other highlight have none either.
        let found = |annotation: &Annotation| layers.contains(&(annotation.layers(0), 1.0));
        assert!(expected.iter().all(|(_, annotation)| found(annotation)));
        assert_eq!(layers.len(), 6);
        assert!(!found(&annotation(&file, NOTE).annotation));

        // The picture looks the same as the one that goes into the file with an edit.
        let shown = draw(&file);
        for (index, old) in expected {
            let same = Edit::recolored(old.color());
            for new in both(&file, |page| drop(page.revised.insert(index, edit(same)))) {
                assert_eq!(missing(&new).len(), 5);
                let drawn = draw(&new);
                let differences = shown
                    .rgba
                    .iter()
                    .zip(&drawn.rgba)
                    .map(|(a, b)| a.abs_diff(*b));
                assert!(differences.max().unwrap() <= 2, "{index} {rotation}");
            }
        }
    }
}

#[test]
fn notes_without_a_picture_are_drawn() {
    let file = discussion::file("");
    let tile = draw(&file);
    let [r, g, b] = YELLOW;
    let line = Note::line_color(YELLOW);
    // The sheet, and one of the dots.
    assert_eq!(at(&tile, 105, 81), [r, g, b, 255]);
    assert_eq!(at(&tile, 110, 85), [line[0], line[1], line[2], 255]);
    // The highlight without a color, and where the hidden note would be.
    assert_eq!(at(&tile, 100, 252), [r, g, b, 255]);
    assert_eq!(at(&tile, 45, 285), WHITE);
}

#[test]
fn a_page_without_such_annotations_lacks_nothing() {
    let page = "/MediaBox [0 0 100 100] /Annots [<< /Subtype /Link /Rect [0 0 9 9] >> \
                << /Subtype /Square /Rect [0 0 9 9] >> << /Subtype /Text >> 7 null]";
    assert!(missing(&pdf::one_page(page, "")).is_empty());
    assert!(missing(&pdf::one_page("/MediaBox [0 0 100 100]", "")).is_empty());
}

#[test]
fn changes_have_to_fit_the_notes() {
    let original = open(&discussion::file(""));
    for (index, revised) in [
        (HIGHLIGHT, edit(Edit::moved([1.0, 2.0]))),
        (NOTE, edit(Edit::moved([f32::NAN, 2.0]))),
        (BARE_NOTE, edit(Edit::moved([f32::INFINITY, 2.0]))),
        // The window, and the sign for a new text.
        (2, edit(Edit::rewritten("text"))),
        (11, edit(Edit::rewritten("text"))),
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
    let mut changes = Changes::none(2);
    changes.pages[0].annotations = vec![note([f32::NAN, 0.0], "")];
    let result = original.append(&changes);
    assert!(matches!(result, Err(EditError::InvalidChanges(_))));
}

#[test]
fn a_note_keeps_its_size_however_often_it_changes() {
    let mut file = pdf::one_page("/MediaBox [0 0 200 100] /Rotate 90", "");
    [_, file] = both(&file, |page| page.annotations.push(note([9.0; 2], "0")));
    for round in 1..5 {
        let revised = edit(Edit::rewritten(round.to_string()));
        [_, file] = both(&file, |page| drop(page.revised.insert(0, revised)));
    }
    let after = annotation(&file, 0);
    assert!(is_close(&as_note(&after).place, &[9.0; 2]));
    assert!(is_close(&as_note(&after).size, &[20.0; 2]));
    let kinds = parse(&file);
    let list = kinds.pages()[0].raw().get::<Array<'_>>("Annots").unwrap();
    let mut kinds = list.iter::<Dict<'_>>();
    let kind = kinds.next().and_then(|a| a.get::<Name<'_>>("Subtype"));
    assert_eq!(kind.as_deref(), Some(&b"Text"[..]));
}
