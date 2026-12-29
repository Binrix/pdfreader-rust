use std::sync::Arc;

use blatt_testkit::pdf::{PdfBuilder, letter_page};
use blatt_text::{Error, PageText, PdfFile, Rect, SearchQuery, SearchText, TextDocument};

/// Page 0 exercises grouping and render modes, page 1 is rotated by 90 degrees.
fn sample() -> Arc<[u8]> {
    let mut b = PdfBuilder::default();
    let pages = b.reserve();
    let font = b.add_helvetica();
    let content = b.add_stream(
        "BT /F1 12 Tf 72 700 Td (Hello World) Tj ET\n\
         BT /F1 12 Tf 72 680 Td [(Ker) 30 (ning) -1000 (gap)] TJ ET\n\
         BT /F1 12 Tf 72 660 Td 14 TL (Silben-) Tj T* (trennung) Tj ET\n\
         BT /F1 12 Tf 3 Tr 72 600 Td (hidden ocr) Tj ET\n\
         BT /F1 12 Tf 2 Tr 72 580 Td (twice) Tj ET\n\
         BT /F1 20 Tf 72 520 Td (Gr\\374\\337e) Tj ET",
    );
    let first = b.add(letter_page(pages, font, content, ""));
    let rotated_content = b.add_stream("BT /F1 12 Tf 72 700 Td (Rotated) Tj ET");
    let rotated = b.add(letter_page(pages, font, rotated_content, "/Rotate 90"));
    b.finish(pages, &[first, rotated], "")
}

fn first_page() -> PageText {
    TextDocument::open(&PdfFile::new(sample()))
        .unwrap()
        .page_text(0)
        .unwrap()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn groups_characters_into_words_and_lines() {
    assert_eq!(
        first_page().text(),
        "Hello World\nKerning gap\nSilben-\ntrennung\nhidden ocr\ntwice\nGrüße"
    );
}

#[test]
fn a_blank_glyph_without_a_mapping_is_a_space() {
    let mut b = PdfBuilder::default();
    let pages = b.reserve();
    let font = b.add(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
         /Encoding << /Type /Encoding /Differences [ 2 /g3 ] >> >>",
    );
    let content = b.add_stream("BT /F1 12 Tf 72 700 Td (two\\002words) Tj ET");
    let first = b.add(letter_page(pages, font, content, ""));
    let doc = TextDocument::open(&PdfFile::new(b.finish(pages, &[first], ""))).unwrap();
    assert_eq!(doc.page_text(0).unwrap().text(), "two words");
}

#[test]
fn boxes_are_in_top_left_page_space() {
    let page = first_page();
    assert_eq!((page.width, page.height), (612.0, 792.0));
    let h = page.chars[0];
    assert_eq!(h.c, 'H');
    // Baseline at y = 700 from the bottom is 92 from the top.
    assert!(close(h.origin.x, 72.0) && close(h.origin.y, 92.0), "{h:?}");
    // Helvetica's H is 722/1000 em wide; ascent and descent are 0.8 and 0.2 em.
    assert!(close(h.bbox.x1, 72.0 + 8.664), "{h:?}");
    assert!(
        close(h.bbox.y0, 92.0 - 9.6) && close(h.bbox.y1, 92.0 + 2.4),
        "{h:?}"
    );

    let hello = &page.words[0];
    assert_eq!(page.word_text(0), "Hello");
    // H e l l o = 722 + 556 + 222 + 222 + 556 = 2278/1000 em.
    assert!(
        close(hello.bbox.x1 - hello.bbox.x0, 2.278 * 12.0),
        "{hello:?}"
    );

    let run = &page.runs[0];
    assert_eq!(run.font_size, 12.0);
    assert_eq!(run.direction, (1.0, 0.0));
    assert!(run.visible && !run.vertical);
}

#[test]
fn invisible_text_is_kept_and_marked() {
    let page = first_page();
    let hidden = page.chars.iter().find(|c| c.c == 'o' && c.origin.y > 190.0);
    let run = &page.runs[hidden.unwrap().run as usize];
    assert!(!run.visible);
}

#[test]
fn fill_and_stroke_text_is_not_duplicated() {
    let page = first_page();
    let twice = page.find(&SearchQuery::new("twice").unwrap());
    assert_eq!(twice.len(), 1);
    assert_eq!(twice[0].chars.len(), 5);
}

#[test]
fn text_of_equal_length_over_other_text_is_kept() {
    let mut b = PdfBuilder::default();
    let pages = b.reserve();
    let font = b.add_helvetica();
    // The second line is filled and stroked, so all of its texts arrive twice.
    let content = b.add_stream(
        "BT /F1 12 Tf 72 700 Td (Total 000) Tj ET BT /F1 12 Tf 72 700 Td (Total 512) Tj ET\n\
         BT /F1 12 Tf 2 Tr 72 600 Td (_____) Tj ET BT /F1 12 Tf 2 Tr 72 600 Td (12345) Tj ET",
    );
    let first = b.add(letter_page(pages, font, content, ""));
    let doc = TextDocument::open(&PdfFile::new(b.finish(pages, &[first], ""))).unwrap();
    let page = doc.page_text(0).unwrap();
    for text in ["Total 000", "Total 512", "_____", "12345"] {
        let count = page.find(&SearchQuery::new(text).unwrap()).len();
        assert_eq!(count, 1, "{text}");
    }
}

#[test]
fn search_finds_hyphenated_words_across_lines_with_two_rects() {
    let doc = TextDocument::open(&PdfFile::new(sample())).unwrap();
    let matches = doc.find_all(&SearchQuery::new("SILBENTRENNUNG").unwrap());
    assert_eq!(matches.len(), 1);
    let (page, m) = &matches[0];
    assert_eq!(*page, 0);
    assert_eq!(m.rects.len(), 2);
    assert!(m.rects[0].y1 < m.rects[1].y0 + 1.0, "{:?}", m.rects);

    let words = doc.find_all(&SearchQuery::new("world kerning").unwrap());
    assert_eq!(words.len(), 1);
    let grusse = doc.find_all(&SearchQuery::new("GRÜSSE").unwrap());
    assert!(
        grusse.is_empty(),
        "ß does not fold to ss in simple lowercasing"
    );
    assert_eq!(doc.find_all(&SearchQuery::new("grüße").unwrap()).len(), 1);
}

#[test]
fn rotated_pages_run_top_to_bottom() {
    let doc = TextDocument::open(&PdfFile::new(sample())).unwrap();
    let page = doc.page_text(1).unwrap();
    assert_eq!((page.width, page.height), (792.0, 612.0));
    assert_eq!(page.text(), "Rotated");
    let (dx, dy) = page.runs[0].direction;
    assert!(close(dx, 0.0) && close(dy.abs(), 1.0), "{:?}", page.runs[0]);
    let word = page.words[0].bbox;
    assert!(word.height() > word.width(), "{word:?}");
    assert!(word.x0 >= 0.0 && word.x1 <= 792.0 && word.y0 >= 0.0 && word.y1 <= 612.0);
}

#[test]
fn reports_bad_pages_and_broken_files() {
    let doc = TextDocument::open(&PdfFile::new(sample())).unwrap();
    assert_eq!(
        doc.page_text(2).unwrap_err(),
        Error::PageOutOfRange { page: 2, count: 2 }
    );
    assert!(matches!(
        TextDocument::open(&PdfFile::new(*b"not a pdf")),
        Err(Error::Load(_))
    ));
}

#[test]
fn pages_can_be_extracted_on_several_threads() {
    let doc = TextDocument::open(&PdfFile::new(sample())).unwrap();
    let texts: Vec<String> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..2)
            .map(|i| {
                let doc = &doc;
                s.spawn(move || doc.page_text(i).unwrap().text())
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(texts[1], "Rotated");
}

#[test]
fn kept_text_gives_the_matches_of_the_page() {
    let doc = TextDocument::open(&PdfFile::new(sample())).unwrap();
    for page in 0..doc.page_count() {
        let page = doc.page_text(page).unwrap();
        let kept = SearchText::new(&page);
        for text in [
            "silbentrennung",
            "-",
            "world kerning",
            "e",
            "grüße",
            "Rotated",
            "hidden",
            "n g",
            "absent",
        ] {
            let query = SearchQuery::new(text).unwrap();
            let kept: Vec<Vec<Rect>> = kept.find(&query).map(|m| m.rects().collect()).collect();
            let matches = page.find(&query);
            let rects: Vec<Vec<Rect>> = matches.iter().map(|m| m.rects.clone()).collect();
            assert_eq!(kept, rects, "{text}");
            for m in &matches {
                for (kept, exact) in m.rects.iter().zip(page.rects(m.chars.clone())) {
                    assert!(close(kept.x0, exact.x0) && close(kept.x1, exact.x1));
                    assert!(close(kept.y0, exact.y0) && close(kept.y1, exact.y1));
                }
            }
        }
    }
}
